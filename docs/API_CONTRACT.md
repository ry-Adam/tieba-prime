# 贴吧 Prime 接口契约摘要（REST + WebSocket）

> 核心请求与响应 DTO 定义在 `crates/domain`（通过 `ts-rs` 导出至 `apps/web/src/lib/types/generated/`）。  
> 桌面端本地默认监听 `http://127.0.0.1:<port>`，移动端支持本机回环或远端云服务地址，云端 Docker 同端口托管前端静态资源与 API。  
> 本文档列出主要接口分组；后端 `crates/server/src/routes/mod.rs` 当前共注册 200 条 `/api/*` 路径（251 个方法路由，含签到、收藏、历史、热榜、消息、离线存档、黑名单、顶帖、媒体代理、知识库同步、RP 角色卡/预设/世界书与语音转写等扩展接口），完整路由表与参数定义以源码为准。

## 响应包装
- 常规 JSON 端点统一使用 `{ "ok": true, "data": T }`；错误返回 `{ "ok": false, "error": string, "code": string }`。WebSocket（`/api/ws`）及导出/媒体代理等非普通 JSON 端点除外。
- 鉴权头（启用管理员密码保护或桌面本地 Token 时必填）：`Authorization: Bearer <token>`。

## 1. 系统与鉴权
- `GET  /api/health` -> `SystemHealth`
- `POST /api/auth/login` -> `{ password }` -> `{ token }`（云端模式）
- `GET  /api/ws` -> WebSocket 实时事件推流 `WsEvent`

## 2. 多账号与登录
- `GET    /api/accounts` -> `Account[]`
- `POST   /api/accounts` -> `CreateAccountRequest` -> `Account`
- `DELETE /api/accounts/{id}` -> `{ deleted: true }`
- `POST   /api/accounts/{id}/check` -> `Account`（刷新 SVIP 状态与登录有效性）
- `POST   /api/accounts/qr/start` -> `QrLoginSession`
- `GET    /api/accounts/qr/poll?sign=...` -> `QrLoginSession`
- `POST   /api/accounts/from-browser` -> `{ label?, role, bduss, stoken? }` -> `Account`（桌面内嵌浏览器 / 移动端 WebView 登录同步）

## 3. 贴吧浏览与用户档案
- `GET    /api/forums` -> `Forum[]`（已绑定管辖吧与关注/常逛吧）
- `POST   /api/forums/bind` -> `{ fname, account_id? }` -> `Forum`（规避同名空吧并探测吧务权限）
- `PATCH  /api/forums/{fid}` -> `{ is_pinned?, patrol_enabled?, active_preset_id? }` -> `Forum`
- `DELETE /api/forums/{fid}` -> `{ deleted: true }`
- `GET    /api/forums/{fid}/threads?page=1&sort=0&account_id=...` -> `{ items: ThreadSummary[], has_more: bool }`（过滤广告帖并附带逛吧规则展示模式与标签）
- `GET    /api/threads/{tid}?fid=...&page=1&lz_only=false&account_id=...` -> `ThreadDetail`
- `GET    /api/threads/{tid}/posts/{pid}/comments?page=1` -> `{ items: CommentItem[], has_more: bool }`
- `GET    /api/users/search?query=...` -> `UserSearchResponse`（多源用户搜索：昵称、贴吧号、用户名、`portrait`、本地曾用名）
- `GET    /api/users/resolve?query=...` -> `UserCard`（标识解析：贴吧号/口令/链接/`portrait`/用户名，附带 `managed_forum_statuses` 与本地快照）
- `GET    /api/users/{portrait}/card` -> `UserCard`
- `GET    /api/users/{portrait}/dossier` -> `UserDossier`（聚合公开关注、定向检测、历史发言、本地留档与活跃时段统计）
- `POST   /api/users/{portrait}/probe-forums` -> `ProbeUserForumsRequest` -> `ProbeUserForumsResponse`（定向查询目标用户在指定贴吧的公开等级与关注状态）
- `PUT    /api/users/{portrait}/note` -> `UserLocalNote` -> `UserLocalNote`

## 4. 吧务处置、批量作业与循环封禁
- `POST   /api/moderation/block` -> `BlockRequest` -> `BlockResult[]`（支持单吧或多吧封禁 1/3/10/30/90 天，可选同步创建循环封禁）
- `POST   /api/moderation/unblock` -> `UnblockRequest` -> `{ ok: true }`
- `POST   /api/moderation/delete` -> `DeleteContentRequest` -> `{ ok: true }`
- `POST   /api/moderation/recover` -> `{ account_id?, fid, tid, pid? }` -> `{ ok: true }`
- `GET    /api/forums/{fid}/blocks?page=1` -> `BanListEntry[]`
- `GET    /api/forums/{fid}/appeals?page=1` -> `UnblockAppeal[]`
- `POST   /api/forums/{fid}/appeals/handle` -> `{ appeal_ids: i64[], refuse: bool }` -> `{ ok: true }`
- `GET    /api/forums/{fid}/bawu-logs?kind=post|user&page=1` -> `BawuLogItem[]`
- `GET    /api/batch-jobs` -> `BatchBanJob[]`
- `POST   /api/batch-jobs/parse` -> `{ raw_text: string, fid: i64 }` -> `BatchBanItem[]`
- `POST   /api/batch-jobs` -> `{ account_id?, fid, day, reason, items: BatchBanItem[] }` -> `BatchBanJob`
- `POST   /api/batch-jobs/{id}/retry-failed` -> `BatchBanJob`
- `GET    /api/loop-bans` -> `LoopBanTask[]`
- `POST   /api/loop-bans` -> `CreateLoopBanRequest` -> `LoopBanTask`
- `PATCH  /api/loop-bans/{id}` -> `{ status?, day?, interval_hours?, reason? }` -> `LoopBanTask`
- `DELETE /api/loop-bans/{id}` -> `{ deleted: true }`
- `POST   /api/loop-bans/{id}/run-now` -> `LoopBanTask`

## 5. 规则、词库、清洗与自动巡检
- `GET/POST   /api/rules/presets` -> `RulePreset[]` / `RulePreset`
- `PUT/DELETE /api/rules/presets/{id}`
- `GET/POST   /api/rules/lore` -> `LoreEntry[]` / `LoreEntry`
- `PUT/DELETE /api/rules/lore/{id}`
- `GET/POST   /api/rules/cleaners` -> `TextCleaner[]` / `TextCleaner`
- `PUT/DELETE /api/rules/cleaners/{id}`
- `POST       /api/rules/test` -> `RuleTestRequest` -> `RuleTestResult`
- `POST       /api/patrol/trigger/{fid}` -> `{ scanned: u32, flagged: u32, executed: u32 }`
- `GET        /api/reviews?status=pending` -> `ReviewItem[]`
- `POST       /api/reviews/{id}/decide` -> `{ decision: "approve" | "dismiss" }` -> `ReviewItem`

## 6. 模型服务商与 AI 助手
- `GET    /api/models/providers` -> `ModelProvider[]`
- `POST   /api/models/providers` -> `UpsertModelProviderRequest` -> `ModelProvider`
- `DELETE /api/models/providers/{id}` -> `{ deleted: true }`
- `POST   /api/models/providers/{id}/test` -> `{ ok: bool, latency_ms: u32, message: string }`
- `GET/PUT /api/assistant/config` -> `AssistantConfig`
- `GET    /api/assistant/sessions/{session_id}/messages` -> `AssistantChatMessage[]`
- `POST   /api/assistant/chat` -> `AssistantChatRequest` -> `AssistantChatMessage`
- `POST   /api/assistant/chat/stream` -> `AssistantChatRequest` -> SSE 流式助手回复
- `POST   /api/assistant/transcribe` -> `TranscribeAudioRequest` -> `TranscribeAudioResponse`（云端 STT 语音转写，请求体上限 24 MiB）
- `POST   /api/assistant/confirm/{token}` -> `{ confirm: bool }` -> `AssistantChatMessage`（一次性人工确认单）
- `GET    /api/assistant/rp/overview` -> `RpOverview`（另有 `/api/assistant/rp/{characters,personas,presets,lore-packs}` CRUD 与导入/导出、会话 RP 绑定 `/api/assistant/sessions/{session_id}/rp` 与 `prompt-preview` 等端点）
- `GET    /api/audit-logs?limit=100` -> `AuditEvent[]`

## 7. 多渠道提醒
- `GET    /api/notifications/channels` -> `NotificationChannel[]`
- `POST   /api/notifications/channels` -> `NotificationChannel` -> `NotificationChannel`
- `DELETE /api/notifications/channels/{id}` -> `{ deleted: true }`
- `POST   /api/notifications/channels/{id}/test` -> `{ ok: bool, message: string }`
- `GET    /api/notifications/routes` -> `NotificationRoute[]`
- `POST   /api/notifications/routes` -> `NotificationRoute` -> `NotificationRoute`
- `DELETE /api/notifications/routes/{id}` -> `{ deleted: true }`
