# Tieba Prime Server Specification (`crates/server`)

`crates/server` (`tieba-prime`) is the Rust backend binary and library used across three runtime profiles:
1. **Desktop Local Process** (`mode = "desktop"` default in `cli.rs` / `lib.rs`, also accepting `"desktop_local"`): spawned by Electron on `127.0.0.1:<port>`, optional local bearer token, SQLite WAL database.
2. **Android Embedded Core** (`mode = "mobile_local"` set by `apps/mobile/src-tauri/src/lib.rs`): started in-process via `start_embedded_server(ServerConfig)` inside Tauri 2 Android on `127.0.0.1:0`, SQLite WAL database.
3. **Cloud / Self-Hosted Server** (`mode = "cloud"`, also accepting aliases `"cloud_server"`, `"self_hosted"`, `"self-hosted"`): standalone Linux binary serving REST/WS API and `rust-embed` static SPA (`apps/web/dist`), supporting SQLite WAL (`sqlite://...`) or PostgreSQL (`postgres://...`), with **mandatory fail-closed admin password authentication** (rejects requests with `401 Unauthorized` when unconfigured, unless `--fixture-mode` is explicitly set).

Default port in `cli.rs`: `38123` for standard builds, `18765` when compiled with `--features embed-web` (Lite and Docker builds).

## Module Layout

```text
crates/server/
├── migrations/
│   ├── sqlite/0001_init.sql
│   └── postgres/0001_init.sql
└── src/
    ├── lib.rs               # ServerConfig, BoundServer, start_embedded_server, build_router
    ├── main.rs              # Process entrypoint, tracing init, graceful shutdown
    ├── cli.rs               # CLI args / env parsing, data dir & master key resolution
    ├── crypto.rs            # AES-256-GCM encryption for stored secrets
    ├── auth.rs              # Bearer token, admin password login, WS query token middleware
    ├── instance_lock.rs     # Single-instance lock per database directory
    ├── embed.rs             # rust-embed serving apps/web/dist with SPA fallback
    ├── ws.rs                # Broadcast WebSocket hub emitting WsEvent
    ├── scheduler.rs         # Background tokio loops: loop-ban, patrol, notification flush, usage, retention
    ├── due_runner.rs        # One-shot due-task runner
    ├── bump.rs              # Thread bump scheduling helpers
    ├── ops.rs / ops_store.rs# Browse/sign/history/cleanup support
    ├── hot_cache.rs         # Hot-topic / transient caches
    ├── update.rs            # GitHub Releases update check & SHA-256 checksum hints
    ├── zip_export.rs        # Batch image / archive ZIP export
    ├── automation_store/    # Sign/bump task persistence helpers
    ├── capability_registry/ # Dynamic capability discovery registry for AI assistant
    ├── history_analysis/    # User history analysis & IP-timezone activity inference
    ├── db/                  # Explicit DbBackend::Sqlite(SqlitePool) | DbBackend::Postgres(PgPool) enum (no AnyPool)
    ├── state/               # AppState submodules (accounts, moderation, patrol, dossier, assistant_*, caches, etc.)
    └── routes/
        ├── mod.rs           # `{ ok, data } / { ok, error, code }` envelope, CORS policy & 200-path (251-method) Axum router
        ├── system.rs        # /api/health, /api/system/*, /api/auth/*, /api/ws
        ├── accounts.rs      # /api/accounts/*, QR login, from-browser sync
        ├── forums/          # /api/forums/*, threads, posts, replies, users
        ├── users.rs         # /api/users/* (search, resolve, card, dossier, probe-forums, note)
        ├── tieba.rs         # /api/feed, /api/search/*, /api/hot-topics/*, /api/messages/*, /api/media/*
        ├── moderation.rs    # block, unblock, delete, recover, blocks, appeals, bawu-logs, batch-jobs, loop-bans
        ├── rules.rs         # presets, lore, cleaners, /api/rules/test, patrol trigger, review queue
        ├── knowledge.rs     # /api/knowledge/* packs & sync
        ├── analysis.rs      # /api/analysis/* forum/history profiles
        ├── automation.rs    # /api/thread-bumps/*, /api/sign/* automation endpoints
        ├── assistant.rs     # model providers, assistant config, sessions/messages, chat/stream, transcribe, confirm, audit logs
        ├── assistant_rp.rs  # RP characters, personas, presets, lore packs, import/export, session RP & prompt preview
        ├── notifications.rs # channels, test, routes
        ├── ops/             # bookmarks, history, blacklist, cleanup, stats, sign
        └── internal_desktop.rs # Desktop-only internal coordination endpoints
```

## Database Schema (43 Tables)

Base schema lives in `crates/server/migrations/sqlite/0001_init.sql` (and `migrations/postgres/0001_init.sql`) with incremental runtime migrations in `crates/server/src/db/migrations.rs`. Current SQLite table set:

- **Accounts & settings**: `accounts`, `app_settings`, `forums`, `model_providers`, `daily_usage_stats`
- **Moderation & patrol**: `batch_ban_jobs`, `loop_ban_tasks`, `patrol_runs`, `patrol_seen_items`, `patrol_thread_watermarks`, `review_queue`, `audit_events`
- **Rules & knowledge**: `rule_presets`, `lore_entries`, `text_cleaners`, `forum_analysis_profiles`
- **Users, archives & browsing**: `user_local_notes`, `user_forum_snapshots`, `user_alias_history`, `user_post_archive`, `user_history_analysis_cache`, `archive_sync_state`, `bookmarks`, `read_history`, `message_snapshots`
- **Assistant & RP**: `assistant_config`, `assistant_sessions`, `assistant_messages`, `assistant_memories`, `assistant_user_profiles`, `assistant_session_rp`, `confirm_cards`, `rp_characters`, `rp_personas`, `rp_presets`, `rp_lore_packs`
- **Automation & notifications**: `sign_configs`, `sign_logs`, `thread_bump_tasks`, `thread_bump_logs`, `notification_channels`, `notification_routes`, `notification_deliveries`

## Key Server Behaviors

- **CORS Policy (`routes/mod.rs`)**:
  - In non-cloud modes, `is_allowed_local_origin` restricts cross-origin requests to loopback origins (`127.0.0.1`, `localhost`, `[::1]`).
  - In cloud / self-hosted modes (`cloud` / `cloud_server` / `self_hosted` / `self-hosted`), `TIEBA_PRIME_ALLOWED_ORIGINS` configures explicit allow-listed origins. If left unset, `CorsLayer::new()` does not register an `allow_origin` whitelist.
- **Fixture Mode (`--fixture-mode` / `TIEBA_PRIME_FIXTURE_MODE`)**: seeds deterministic sample data and allows local tests to exercise REST/WS endpoints without connecting to live Tieba servers.
- **Persistent Loop-Ban Scheduler (`scheduler.rs`, `state/batch_loop_ban.rs`)**: recovers interrupted batch jobs at startup, checks due `loop_ban_tasks` using a claim lease (`lease_until`), schedules the next run at `now + interval_hours.clamp(1, 8760)` hours after execution (or applies minute-level backoff on failure), broadcasts `WsEvent::LoopBanUpdated`, and dispatches notifications.
- **Incremental Forum Patrol Scheduler**: wakes for forums with `patrol_enabled = true`, fetches latest threads, skips `patrol_seen_items`, runs `RuleEngine::evaluate_patrol_item`, handles `AutoExecute` / `SendToReview` / `CircuitBreakerTripped` / `DryRunMatched`, broadcasts WebSocket events, and triggers configured notifications.
- **Moderation Block**: `POST /api/moderation/block` accepts `fids: Vec<i64>`, respects `day` (`1..=90`) and `is_loop_ban` override, optionally creates `loop_ban_tasks` when `create_loop_ban == true`, and returns `Vec<BlockResult>`.
- **Assistant Tool Executor**: implements `AssistantToolExecutor` backed by `AppState` across 7 permission domains wired to `Store`, `TiebaGateway`, `RuleEngine`, and `NotificationDispatcher`.
