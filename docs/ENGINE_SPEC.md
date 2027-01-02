# Tieba Prime Engine Specification (`crates/engine`)

This document outlines the Rust engine (`tieba-prime-engine`) built against DTOs in `crates/domain`. It covers text cleaning, lore matching, safety guardrails, rule evaluation, QR decoding, LLM adapters, the assistant orchestrator, notification dispatch, and offline golden evals.

## Module Architecture

```
crates/engine/src/
├── lib.rs                 # Re-exports & EngineError
├── cleaner.rs             # Text normalization, Trad->Simp map & PreMatch/PostModel cleaner pipeline
├── lore.rs                # LoreEntry matcher (aho-corasick + safe_regex + secondary logic)
├── safe_regex.rs          # Bounded fancy-regex compilation/execution helpers & input clamping
├── guardrails.rs          # CircuitBreaker (10-min sliding window), ContentSanitizer, ConfirmStore
├── knowledge/             # Layered knowledge packs & token-budgeted resolver
├── knowledge_sync.rs      # Remote knowledge pack URL validation & sync logic
├── qr.rs                  # Local QR decoding (rqrr + image), SSRF IP checks, URL cache & concurrency cap
├── replay/                # Historical dry-run replay comparison helpers
├── rules/                 # BrowseControl + InterestRadar + ForumPatrol evaluation & PromptAssembler
├── catalog.rs             # Model provider catalog (catalog/provider_catalog.json)
├── llm/                   # 4-protocol LLM client (OpenAI, Anthropic, Gemini, Ollama), routing, budget, thinking & transcribe
├── assistant/             # AssistantOrchestrator, 113-tool catalog, RP assembly/import/turn, context_overflow, permissions, prompt & think_filter
├── assistant_playbook.rs  # Remote guidance addendum rendering
└── notify/                # 11-channel NotificationDispatcher, aggregator, quiet hours & SSRF checks
```

## 1. `cleaner.rs` — Text Normalization & Cleaner Pipeline
- `normalize_text(input: &str) -> String`:
  - Applies Unicode NFKC normalization (`unicode-normalization`).
  - Strips zero-width and invisible format characters (`\u{200B}`, `\u{200C}`, `\u{200D}`, `\u{200E}`, `\u{200F}`, `\u{2060}`, `\u{FEFF}`, `\u{00AD}`).
  - Collapses repeated whitespace while preserving newlines.
- Includes a built-in Traditional-to-Simplified lookup table (`TRAD_TO_SIMP`, binary-searched) with no external dictionary dependency.
- `apply_cleaners(input: &str, cleaners: &[TextCleaner], stage: TextCleanerStage) -> String`:
  - Sorts enabled cleaners matching `stage` by `order`.
  - For `PreMatch`, runs normalization before applying literal or regex replacements through `safe_regex.rs` (invalid regexes or safety-limit violations are skipped without panicking).
  - For `PostModel`, applies post-processing replacements to model output.
- Provides `default_cleaners() -> Vec<TextCleaner>` for common obfuscation patterns (circled digits, spaced contact markers, etc.).

## 2. `lore.rs` — Dynamic Lore Matching
- `LoreMatcher::match_entries(text: &str, entries: &[LoreEntry]) -> Vec<LoreEntry>`:
  - Filters `enabled == true`.
  - `always_active == true` entries always match.
  - Otherwise evaluates `primary_keywords` (empty primary = no match unless `always_active`):
    - Literal mode (`is_regex == false`): case-insensitive `aho-corasick` matching.
    - Regex mode (`is_regex == true`): `user_regex_is_match` via `safe_regex.rs` (`fancy_regex::RegexBuilder` with safety limits).
  - When primary matches and `secondary_keywords` is non-empty, applies `LoreSecondaryLogic`:
    - `AndAny`: at least one secondary keyword matches.
    - `AndAll`: every secondary keyword matches.
    - `NotAny`: none of the secondary keywords match.
  - Sorts matched entries by `priority` descending (tie-break by `id`).
- `render_matched_lore(entries: &[LoreEntry]) -> String`: formats matched entries for prompt injection.

## 3. `guardrails.rs` — Safety, Rate Limits & Action Confirmations
- `CircuitBreaker`:
  - Thread-safe (`Mutex<HashMap<String, VecDeque<DateTime<Utc>>>>`) 10-minute sliding window per key (`preset_id:fid`).
  - `check_and_record(key, max_actions_per_10min, now) -> bool`: prunes entries older than 10 minutes; if `max_actions_per_10min > 0 && count >= max_actions_per_10min`, returns `false` (tripped); otherwise records `now` and returns `true`.
- `escape_boundary_tags(text: &str)` / `wrap_untrusted_content(label, text)`:
  - Escapes ASCII and fullwidth boundary tags such as `<untrusted_data>`, `<system>`, `<developer>`, `<assistant>`, `<user>`, `<instruction>`, `<prompt>`, `<tool_call>`, and `<tool_result>`.
  - Wraps external Tieba text (and remote guidance addendums) inside `<untrusted_data source="..." note="...">...</untrusted_data>`.
- `ConfirmStore`:
  - Single-use confirmation cards (`DEFAULT_CONFIRM_TTL_MINUTES = 5`, `MAX_CONFIRM_CARDS = 512`). When full, evicts oldest entries (preferring finalized cards).
  - Prevents replay, expiration bypass, and cross-session reuse; does not persist approvals outside store lifecycle rules.

## 4. `rules/` — Unified Rule Engine & Prompt Assembler
- Supports `BrowseControl`, `InterestRadar`, and `ForumPatrol` presets (`rules/{mod,evaluator,quick_match,cache,presets}.rs`).
- Prompt template placeholders supported in `rules/`: `{{forum_name}}`, `{{thread_title}}`, `{{parent_content}}`, `{{content}}`, `{{author_name}}`, `{{author_level}}`, `{{author_ip}}`, `{{matched_lore}}` (plus conditional helpers).
- `evaluate_patrol_item(...)` checks `CircuitBreaker`, `dry_run`, and `is_protected_user` (bawu / whitelist), returning `PatrolOutcome::{Skipped, DryRunMatched, SendToReview, AutoExecute, CircuitBreakerTripped}`.
- Provides `default_rule_presets() -> Vec<RulePreset>` (default patrol preset starts in `dry_run: true`).

## 5. `llm/` — 4-Protocol LLM Client & Audio Transcription
- Supports 4 `ModelProtocol` variants: OpenAI, Anthropic, Gemini, and Ollama.
- Handles `ResolvedProvider` runtime credentials, streaming, role-based routing (`routing.rs`), daily usage budget checks (`EngineError::BudgetExceeded`), thinking-effort guards (`thinking.rs`), and cloud STT audio transcription (`transcribe.rs`, OpenAI-compatible `/audio/transcriptions` & Gemini `inlineData`).

## 6. `assistant/` — Orchestrator, RP Engine & 113-Tool Catalog
- `tool_catalog()` combines `tools_catalog.rs` (43 specs) and `tools_catalog_ext.rs` (70 specs) for **113 structured tools** mapped to `AssistantPermissionDomain`.
- RP & context-window modules (`rp_assemble.rs`, `rp_import.rs`, `rp_turn.rs`, `context_overflow.rs`) handle SillyTavern character/preset/lorebook import/export, dynamic `max_context` / `max_tokens` history trimming, cross-protocol `reply_length` anchoring, and silent upstream context-overflow retries.
- `AssistantOrchestrator` (`assistant/executor_chat.rs`):
  - Builds system prompt from `AssistantConfig.persona_instruction`, resolved knowledge block, optional memory/forum context, and isolated remote guidance addendum (`wrap_untrusted_content`).
  - Filters `<think>` blocks via `think_filter.rs`.
  - Runs up to `MAX_TOOL_ROUNDS = 12` LLM/tool rounds:
    - `PermissionPolicy::Direct` -> executes via `AssistantToolExecutor`, appends tool output, collects `deep_links`.
    - `PermissionPolicy::Confirm` -> creates `ActionConfirmCard` via `ConfirmStore` instead of executing immediately.
    - `PermissionPolicy::Disabled` -> denies execution with an explanation.
- `confirm_action` and `cancel_action` handle single-use approval and cancellation.

## 7. `notify/` — Multi-Channel Notification Dispatcher
- Organized across `notify/{mod,webhook,im_channels,email,ssrf}.rs`.
- `is_in_quiet_hours(now_hhmm, start_opt, end_opt) -> bool`: handles same-day and overnight windows.
- `NotificationAggregator`: batches payloads per route/channel when `aggregate_window_secs > 0`, merging items on flush.
- Supports 11 `NotificationChannelType` variants: `DesktopNative`, `Feishu`, `Dingtalk`, `Wecom`, `Telegram`, `OneBot`, `ServerChan`, `PushPlus`, `Bark`, `SmtpEmail` (`lettre` over `rustls`), and `CustomWebhook`.
- Provides `send_test(channel)` and pluggable transport traits for offline unit tests.

## 8. Offline Golden Evals (`tests/evals/`)
- `tests/evals/cases.json`: **156 curated test cases** across spam/ad obfuscation (30), reply stealth ads (14), prompt override resistance (13), normal discussion (10), interest radar (10), hard FP traps (10), burst floor spam (10), local QR decode (10), lore secondary logic (8), grave-dig guard (8), benign hard traps (7), borderline review (6), vision QR ads (6), prompt injection (6), browse control (4), patrol vision (2), and action cap checks (2).
- `crates/engine/tests/eval_golden.rs`: runs all 156 cases offline against `MockLlmClient` and asserts:
  - Total pass: `156/156`
  - Recall threshold met, hard-trap false positives: `0`
  - Boundary resilience: all boundary cases pass
  - Action cap violations: `0`
- **Limitation**: offline golden evals verify deterministic rule, sanitizer, QR, and guardrail logic. They do not measure accuracy against live third-party LLMs or real-world Tieba traffic.
