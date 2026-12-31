CREATE TABLE IF NOT EXISTS accounts (
    id TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    role TEXT NOT NULL,
    user_id INTEGER NOT NULL,
    tieba_uid INTEGER NOT NULL DEFAULT 0,
    user_name TEXT NOT NULL,
    nick_name TEXT NOT NULL,
    portrait TEXT NOT NULL,
    avatar_url TEXT NOT NULL DEFAULT '',
    is_svip INTEGER NOT NULL DEFAULT 0,
    max_block_days INTEGER NOT NULL DEFAULT 10,
    status TEXT NOT NULL,
    is_default INTEGER NOT NULL DEFAULT 0,
    bduss_enc TEXT NOT NULL,
    stoken_enc TEXT,
    last_checked_at TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS forums (
    fid INTEGER PRIMARY KEY,
    fname TEXT NOT NULL,
    avatar_url TEXT NOT NULL DEFAULT '',
    slogan TEXT NOT NULL DEFAULT '',
    member_num INTEGER NOT NULL DEFAULT 0,
    post_num INTEGER NOT NULL DEFAULT 0,
    user_role TEXT NOT NULL,
    mod_check_status TEXT NOT NULL DEFAULT 'confirmed',
    managed_by_account_id TEXT,
    is_pinned INTEGER NOT NULL DEFAULT 0,
    patrol_enabled INTEGER NOT NULL DEFAULT 0,
    active_preset_id TEXT,
    last_patrol_cursor_tid INTEGER,
    patrol_interval_secs INTEGER NOT NULL DEFAULT 180,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS user_local_notes (
    portrait TEXT PRIMARY KEY,
    alias TEXT NOT NULL DEFAULT '',
    color TEXT NOT NULL DEFAULT '#64748b',
    tags_json TEXT NOT NULL DEFAULT '[]',
    note TEXT NOT NULL DEFAULT '',
    is_whitelisted INTEGER NOT NULL DEFAULT 0,
    violation_count INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS user_forum_snapshots (
    fid INTEGER NOT NULL,
    portrait TEXT NOT NULL,
    fname TEXT NOT NULL DEFAULT '',
    user_name TEXT NOT NULL DEFAULT '',
    nick_name TEXT NOT NULL DEFAULT '',
    level INTEGER NOT NULL DEFAULT 0,
    level_name TEXT NOT NULL DEFAULT '',
    is_follow INTEGER,
    sign_days INTEGER,
    bawu_role TEXT NOT NULL DEFAULT 'none',
    last_seen_at TEXT NOT NULL,
    PRIMARY KEY (fid, portrait)
);

CREATE TABLE IF NOT EXISTS batch_ban_jobs (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL DEFAULT '',
    fid INTEGER NOT NULL,
    fname TEXT NOT NULL,
    day INTEGER NOT NULL,
    reason TEXT NOT NULL,
    total INTEGER NOT NULL,
    succeeded INTEGER NOT NULL DEFAULT 0,
    failed INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL,
    items_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS loop_ban_tasks (
    id TEXT PRIMARY KEY,
    account_id TEXT NOT NULL,
    fid INTEGER NOT NULL,
    fname TEXT NOT NULL,
    portrait TEXT NOT NULL,
    user_id INTEGER NOT NULL DEFAULT 0,
    user_name TEXT NOT NULL DEFAULT '',
    nick_name TEXT NOT NULL DEFAULT '',
    day INTEGER NOT NULL,
    interval_hours INTEGER NOT NULL,
    reason TEXT NOT NULL,
    status TEXT NOT NULL,
    executed_rounds INTEGER NOT NULL DEFAULT 0,
    total_rounds INTEGER,
    last_run_at TEXT,
    next_run_at TEXT NOT NULL,
    last_error TEXT,
    consecutive_failures INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS rule_presets (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    payload_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS lore_entries (
    id TEXT PRIMARY KEY,
    category TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    shared_with_assistant INTEGER NOT NULL DEFAULT 0,
    payload_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS text_cleaners (
    id TEXT PRIMARY KEY,
    stage TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    sort_order INTEGER NOT NULL DEFAULT 0,
    payload_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS review_queue (
    id TEXT PRIMARY KEY,
    fid INTEGER NOT NULL,
    status TEXT NOT NULL,
    account_id TEXT,
    payload_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS model_providers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    protocol TEXT NOT NULL,
    thinking_effort TEXT NOT NULL DEFAULT 'auto',
    enabled INTEGER NOT NULL DEFAULT 1,
    api_key_enc TEXT,
    payload_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS assistant_config (
    id TEXT PRIMARY KEY,
    payload_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS assistant_messages (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    role TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_assistant_messages_session ON assistant_messages (session_id, created_at);

CREATE TABLE IF NOT EXISTS audit_events (
    id TEXT PRIMARY KEY,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    ok INTEGER NOT NULL,
    payload_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_audit_events_created ON audit_events (created_at);

CREATE TABLE IF NOT EXISTS notification_channels (
    id TEXT PRIMARY KEY,
    channel_type TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1,
    secrets_enc TEXT,
    payload_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS notification_routes (
    id TEXT PRIMARY KEY,
    enabled INTEGER NOT NULL DEFAULT 1,
    payload_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS patrol_seen_items (
    item_key TEXT PRIMARY KEY,
    fid INTEGER NOT NULL,
    seen_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_patrol_seen_fid ON patrol_seen_items (fid);

CREATE TABLE IF NOT EXISTS user_post_archive (
    id TEXT PRIMARY KEY,
    portrait TEXT NOT NULL,
    fid INTEGER NOT NULL,
    fname TEXT NOT NULL,
    tid INTEGER NOT NULL,
    pid INTEGER,
    cid INTEGER,
    floor INTEGER,
    title TEXT NOT NULL,
    content TEXT NOT NULL,
    create_time INTEGER NOT NULL,
    nick_name TEXT NOT NULL,
    ip_location TEXT NOT NULL DEFAULT '',
    source TEXT NOT NULL,
    captured_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_user_post_archive_portrait ON user_post_archive (portrait, create_time);
CREATE INDEX IF NOT EXISTS idx_user_post_archive_fid ON user_post_archive (fid);

CREATE TABLE IF NOT EXISTS user_alias_history (
    portrait TEXT NOT NULL,
    nick_name TEXT NOT NULL,
    user_id INTEGER NOT NULL DEFAULT 0,
    tieba_uid INTEGER NOT NULL DEFAULT 0,
    user_name TEXT NOT NULL DEFAULT '',
    first_seen_at TEXT NOT NULL,
    last_seen_at TEXT NOT NULL,
    PRIMARY KEY (portrait, nick_name)
);
CREATE INDEX IF NOT EXISTS idx_user_alias_nick ON user_alias_history (nick_name);

CREATE TABLE IF NOT EXISTS notification_deliveries (
    id TEXT PRIMARY KEY,
    channel_id TEXT NOT NULL,
    channel_name TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    status TEXT NOT NULL,
    error TEXT,
    attempts INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_notification_deliveries_created ON notification_deliveries (created_at);

CREATE TABLE IF NOT EXISTS patrol_thread_watermarks (
    fid INTEGER NOT NULL,
    tid INTEGER NOT NULL,
    last_reply_count INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (fid, tid)
);

CREATE TABLE IF NOT EXISTS patrol_runs (
    id TEXT PRIMARY KEY,
    fid INTEGER NOT NULL,
    forum_name TEXT NOT NULL,
    started_at TEXT NOT NULL,
    scanned_threads INTEGER NOT NULL DEFAULT 0,
    scanned_replies INTEGER NOT NULL DEFAULT 0,
    scanned_images INTEGER NOT NULL DEFAULT 0,
    cache_hits INTEGER NOT NULL DEFAULT 0,
    llm_calls INTEGER NOT NULL DEFAULT 0,
    queued_reviews INTEGER NOT NULL DEFAULT 0,
    auto_executed INTEGER NOT NULL DEFAULT 0,
    radar_alerts INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_patrol_runs_started ON patrol_runs (started_at);

CREATE TABLE IF NOT EXISTS daily_usage_stats (
    usage_date TEXT PRIMARY KEY,
    used_tokens INTEGER NOT NULL DEFAULT 0,
    prompt_tokens INTEGER NOT NULL DEFAULT 0,
    cached_input_tokens INTEGER NOT NULL DEFAULT 0,
    cache_creation_tokens INTEGER NOT NULL DEFAULT 0,
    completion_tokens INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);
