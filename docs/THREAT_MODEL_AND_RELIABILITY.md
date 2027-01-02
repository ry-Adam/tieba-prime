# 威胁模型与生产可靠性手册

本文与面向最终用户的 [SECURITY.md](../SECURITY.md) 互补，面向工程评审与自托管运维，梳理 **贴吧 Prime** 在三种运行模式下的信任边界、攻击面与已落实缓解措施、存储并发与故障降级行为，以及当前**明确未覆盖的局限与非目标**。

---

## 一、三运行模式信任边界与资产清单

`crates/server`（`tieba-prime`）以同一套 Axum + SQLx 核心支撑三种运行模式（默认端口：普通构建 `38123`，`--features embed-web` 构建 `18765`，定义于 `crates/server/src/cli.rs`）：

| 运行模式 | `mode` 值 / 入口 | 监听与鉴权边界 | 持久化存储 | 主要威胁假设 |
| :--- | :--- | :--- | :--- | :--- |
| **桌面端本地进程** | `desktop`（默认）；Electron 子进程拉起（路由鉴权兼容 `desktop_local`） | `127.0.0.1:<port>`，可选本地 bearer token；单向凭据桥接仅允许带哈希校验的 `desktop_bridge_secret` | 本机 SQLite WAL（`tieba-prime.db`），主密钥存于 `master.key` | 同机其他网页 CSRF/DNS 重绑定、本地端口探测、恶意内容诱导 AI 执行写操作 |
| **Android 内嵌核心** | `mobile_local`（`apps/mobile/src-tauri/src/lib.rs` 进程内调用 `start_embedded_server`） | `127.0.0.1:0` 进程内随机回环端口，WebView 同源访问 | 应用沙箱内 SQLite WAL | 第三方贴吧内容/图床 SSRF、系统杀后台导致的任务中断、软键盘与弱网状态异常 |
| **公网自托管** | `cloud` / `cloud_server`（Docker / 独立二进制 + `rust-embed` SPA） | 反代 TLS 终结；必填强随机 `TIEBA_PRIME_MASTER_KEY` 与管理口令；仅受控反代下开 `TIEBA_PRIME_TRUST_PROXY=1`；CORS 默认收口（按 `TIEBA_PRIME_ALLOWED_ORIGINS` 白名单放行） | SQLite WAL 或 PostgreSQL | 公网口令爆破、未授权管理 API/WS 访问、伪造转发头绕过限流、多端并发写冲突 |

```mermaid
flowchart TD
    subgraph Untrusted["不可信外部输入"]
        Tieba["百度贴吧帖子 / 昵称 / 签名 / 私信"]
        Img["远程图片 / 媒体代理目标"]
        Card["导入的角色卡 / 预设 / 世界书 / 音频"]
    end

    subgraph Boundary["贴吧 Prime 运行边界（desktop / mobile_local / cloud）"]
        API["Axum Router + 鉴权 / CORS / 请求体上限"]
        Guard["脱敏 / 边界标签 / 权限域 / ConfirmStore / CircuitBreaker"]
        SSRF["URL 白名单 / 私网拦截 / DNS-Pinning"]
        DB["SQLite WAL / PostgreSQL\n(AES-256-GCM 静态加密列)"]
    end

    subgraph Outbound["受控出站"]
        LLM["用户配置的 LLM 服务商\n(OpenAI / Anthropic / Gemini / Ollama)"]
        Notify["用户配置的通知渠道\n(Webhook / SMTP / IM)"]
    end

    Tieba --> Guard
    Card --> API
    Img --> SSRF
    API --> Guard
    Guard --> DB
    Guard --> LLM
    Guard --> SSRF
    SSRF --> Notify
```

### 核心受保护资产
1. **贴吧账号凭据**：`BDUSS`、`STOKEN`（密文落库为 `accounts.bduss_enc`、`accounts.stoken_enc`）。
2. **第三方服务密钥**：LLM `api_key_enc` 与敏感自定义 HTTP 请求头、通知渠道 `secrets_enc`。
3. **控制面凭据**：`master.key` / `TIEBA_PRIME_MASTER_KEY`、云端管理口令、桌面本地 token 与桥接密钥哈希。
4. **本地私有数据与账号声誉**：本地备注（`local_note`）、白名单、巡检规则与免误封状态。

---

## 二、攻击面与已落实缓解矩阵

| 攻击面 | 风险 | 已落实缓解措施 | 代码与验证依据 |
| :--- | :--- | :--- | :--- |
| **数据库静态泄露** | 备份或 SQLite 文件泄露暴露 Cookie / API Key | 所有敏感凭据经 **AES-256-GCM**（随机 12 字节 Nonce，主密钥经 SHA-256 派生）加密落库；云端启动校验 `is_weak_or_default_master_key`（拒收长度 `< 12` 或模板弱值）；敏感自定义请求头通过 `split_sensitive_headers` / `merge_sensitive_headers` 分离加密与回填；Unix 下收紧 SQLite 文件权限 | `crates/server/src/crypto.rs`、`crates/server/src/db/mod.rs`、`crates/server/tests/security_and_reminders.rs` |
| **跨模式桥接越权** | 云端模式下探测或滥用桌面 Cookie 桥接端点 | `/api/internal/desktop/account-cookies` 仅在非云端桌面模式且配置了 `desktop_bridge_secret_hash` 时响应，其余一律返回 `404`；响应强制附加 `Cache-Control: no-store`、`Pragma: no-cache`、`X-Content-Type-Options: nosniff`、`Referrer-Policy: no-referrer` | `crates/server/tests/security_and_reminders.rs` |
| **SSRF / DNS 重绑定** | 攻击者利用通知 Webhook、SMTP、远程词库同步或图床代理探测内网/云元数据 | `notify/ssrf.rs` 拦截至 `localhost`/`*.local`/`*.internal`/`metadata.google.internal`、RFC1918、回环、链路本地、`198.18.0.0/15`、`240.0.0.0/4` 及 IPv4-mapped/6to4/NAT64/`2001:db8::/32` 等保留段，禁止 URL 内嵌账号密码，并支持 DNS 解析校验与地址固定；图片拉取统一收口至 `qr::validate_tieba_image_url`（禁 `.bcebos.com` 与宽泛 `.baidu.com`） | `crates/engine/src/notify/ssrf.rs`、`crates/engine/src/llm/images.rs`、`crates/server/tests/multimodal_vision_e2e.rs` |
| **提示注入与凭据外泄** | 恶意贴文诱导 AI 泄漏 `BDUSS`/`STOKEN`/本地路径或劫持工具调用 | 外部不可信文本统一经 `wrap_untrusted_content` 包裹，`escape_boundary_tags` 剥离不可见边界字符防闭合逃逸；`redact_sensitive_value` 与 `sanitize_ui_context` 递归脱敏敏感字段；LLM 流式与异常错误路径通过 `scrub_provider_secret` 与 `sanitize_llm_reqwest_error` 擦除服务商密钥 | `crates/engine/src/guardrails.rs`、`crates/engine/src/assistant/confirm.rs`、`crates/engine/src/llm/streaming.rs`、`crates/server/tests/ai_all_features_e2e.rs` |
| **AI 越权写操作 / 重放** | 模型误判或重放请求直接触发封禁、删帖、私信 | 7 大权限域（`BrowseRead`、`LocalAnnotation`、`ModerationWrite`、`LoopBanWrite`、`RuleManagement`、`NotificationConfig`、`EmbeddedBrowser`）× 三级策略（`Direct` / `Confirm` / `Disabled`）+ 一键只读总闸 `read_only_lock`；高危写操作必须经过 `ConfirmStore` 确认卡（默认 TTL `5` 分钟、容量上限 `512`、`consume_confirm_with_payload_at` 单次消费与过期判定、支持 `invalidate_card` 主动失效） | `crates/domain/src/assistant.rs`、`crates/engine/src/guardrails.rs`、`crates/engine/src/assistant/tests_security.rs` |
| **巡检误封与雪崩** | 规则错误、模型抽风或吧务名单接口故障引发批量误封 | `CircuitBreaker` 提供 10 分钟滑动窗口限流（按 `max_actions_per_10min` 拦截，支持 `reset_forum` 单独复位）；数据库异常或吧务名单拉取失败时 **fail-closed**（白名单视作受保护、吧务校验失败降级人工审核 `queued_review_fail_closed`）；默认跳过本人、白名单与同吧吧务；同吧回放受 `ReplayPermit` 并发锁控制 | `crates/engine/src/guardrails.rs`、`crates/server/src/state/patrol.rs`、`crates/server/tests/patrol_and_rules_e2e.rs` |
| **上传炸弹 / MIME 混淆** | 超大文件、伪造图片魔数、恶意音频文件名或危险 MIME 导致 OOM / XSS | 路由层硬限体：`RP_IMPORT_BODY_LIMIT = 16 MiB`、`TRANSCRIBE_BODY_LIMIT = 24 MiB`；音频转写解码后限 `15 MiB`（`MAX_TRANSCRIBE_AUDIO_BYTES`），MIME 白名单仅放行 `webm/mp4/m4a/mp3/wav/ogg/flac/aac`，文件名剥离路径与控制字符；助手图片限单次 `4` 张 / 单张 `6 MiB`，无论是否超过 `800 KiB` 均强制解码校验完整性与 `image::Limits` 尺寸上限（超 `800 KiB` 或长边 `> 1280px` 缩放重编码 JPEG）；媒体代理使用 `sniff_safe_media_mime` 与 `X-Content-Type-Options: nosniff` | `crates/server/src/routes/mod.rs`、`crates/engine/src/llm/transcribe.rs`、`crates/engine/src/llm/images.rs`、`crates/server/src/routes/system.rs` |

---

## 三、数据存储、并发与可靠性设计

### 1. 双库持久化与并发控制
- **SQLite（桌面 / Android / 轻量云端）**：
  - 文件库默认启用 `SqliteJournalMode::Wal`、`synchronous = Normal`、`busy_timeout = 5s`、`foreign_keys = true`，连接池上限 `8`（内存测试库使用 `Memory` 模式与 `max_connections = 1`）。
  - 启动后自动收紧 SQLite 文件权限，并在同一套迁移流程里建表初始化（`crates/server/src/db/mod.rs`）。
- **PostgreSQL（高可用云端）**：
  - 连接池上限 `10`；由 `scripts/ci-check-db-migrations.sh` 在 CI 中持续核对 `crates/server/migrations/sqlite/0001_init.sql` 与 `crates/server/migrations/postgres/0001_init.sql` 的结构一致性，避免双库漂移。

### 2. LLM 上下文超限静默降级与防冷却污染
- **识别与静默降级**（`crates/engine/src/assistant/context_overflow.rs`）：
  - `is_context_length_exceeded_error` 识别四协议常见上下文超限错误（明确排除 `rate limit`、`per minute`、`quota` 等限流词）；
  - `parse_upstream_context_limit` 提取上游允许的最大 token 数；
  - `plan_context_degrade` 收紧输入预算与输出上限（最低保底 `MIN_DEGRADED_MAX_TOKENS = 256`），最多静默降级重发 `MAX_CONTEXT_DEGRADE_RETRIES = 2` 次。
- **防健康冷却污染**（`crates/engine/src/llm/budget.rs`、`crates/engine/src/llm/routing.rs`）：
  - `ProviderHealthRegistry` 默认连续 `3` 次瞬态失败后冷却 `60` 秒；
  - `is_transient_engine_error` 对上下文超限报错**明确返回 `false`**，避免单个超长会话把原本健康的主模型误判为宕机而污染全局路由；
  - `TrackedLlmStream` 在流式异常中断或提前 `Drop` 时安全释放预算预占并更新健康态。

### 3. 失败模式矩阵

| 故障现象 | 自动降级 / 防护行为 | 人工恢复操作 |
| :--- | :--- | :--- |
| LLM 返回上下文超限报错 | 自动收紧输入/输出预算静默重发（最多 2 次），不计入服务商冷却失败次数 | 若仍超限，压缩会话上下文、清理过多附件或切换长上下文模型 |
| 主模型连续返回 408/429/5xx/超时 | 连续 3 次瞬态失败后进入 60s 冷却，自动切往角色路由的备选服务商并透传调用方采样覆盖 | 检查服务商额度/网络；恢复后冷却到期自动探测回归 |
| LLM 流式响应中途断开 | `TrackedLlmStream` 在错误或 `Drop` 时释放预算预占，错误信息擦除 API Key 后回传前端 | 重发消息或切换更稳定的上游网关 |
| 巡检触发 10 分钟限流熔断 | `CircuitBreaker` 阻止后续自动写处置，保留待审项进入收件箱 | 复核规则与误报率后，通过管理接口或界面复位该吧熔断状态（`reset_forum`） |
| 巡检时吧务名单或白名单数据库异常 | 按 **fail-closed** 处理：白名单查询异常视作受保护；吧务身份校验失败降级 `queued_review_fail_closed` 人工审核 | 检查数据库可用性与账号会话有效性，恢复后重新演练或巡检 |
| 确认卡过期（>5 分钟）或重复提交 | `ConfirmStore` 拒绝消费并返回失效/过期提示，防止重放执行 | 重新发起操作并核对新确认卡参数 |
| SQLite 并发写短暂争用 | WAL 读写并发 + `busy_timeout = 5s` 自动等待退避 | 若持续报锁超时，检查是否多进程误挂载同一数据库文件或迁移至 PostgreSQL |
| 通知 Webhook 指向私网 / 发生 DNS 重绑定 | `notify/ssrf.rs` 静态拦截与 DNS 解析校验直接拒绝外发 | 改用公网合法域名目标（禁止内网 IP / 元数据地址） |
| 跨北京时间零点读取签到状态 | 前端 `beijing-date.ts` 自动归零昨日签到态；后端缓存键含 `{cst_day}`，写入前失效缓存 | 如上游状态未同步，点击强制刷新拉取最新列表 |
| 上传音频/图片格式非法或超限 | 路由层限体与解码器白名单立即拒绝并给出明确中文错误，不写入磁盘或转发上游 | 缩短录音（≤15 MiB）或转换为白名单格式后重试 |

---

## 四、已知边界与非目标（坦诚列出成熟度局限）

1. **本机权限完全失陷不在防护范围内**：桌面端与轻享版的 `master.key` 和数据库位于同一本机用户空间，若本机感染恶意软件或被同权限进程读取，仍可还原静态密文；当前未接入全量 OS 硬件密钥库（TPM / Secure Enclave）密封主密钥。
2. **密钥派生依赖高熵主密钥**：`crates/server/src/crypto.rs` 当前使用单次 SHA-256 将 `master_key` 派生为 AES-256 密钥。这适用于系统生成的 32 字节高熵随机密钥，但不等价于带盐抗暴力口令 KDF（Argon2/scrypt）；云端虽拦截 `< 12` 字符及模板弱值，运维仍必须生成高熵随机串。
3. **非商业代码签名与校验链局限**：Windows / macOS 安装包未购买商业 EV / Developer ID 证书；`SHA256SUMS.txt` 本身无独立数字签名，防账号被盗后篡改需配合 `gh attestation verify` 校验 Build Provenance。
4. **离线 CI 与真机/线上 soak test 边界**：CI 全部基于本地 Mock OpenAI Server、fixture 网关与 x86_64 KVM Android 模拟器，不覆盖百度风控变动、ARM64 国产 ROM 后台清理、弱网长连接抖动及高并发多副本 PostgreSQL 压测；部分后端视觉路径细节（参见 `crates/server/tests/multimodal_vision_e2e.rs` 注释）仍需持续迭代与真实环境验证。
5. **明确非目标**：本项目不提供中心化多租户 SaaS 账号托管；不承诺绕过百度贴吧人机验证或风控策略；不保证 AI 内容判定零误伤（吧务写操作必须保持人工审核/确认卡作为最终兜底）。

---

## 五、相关文档

- [安全策略与信任说明（面向用户与漏洞报告）](../SECURITY.md)
- [工程方法论与 AI 辅助高密度交付实践](./ENGINEERING_WORKFLOW.md)
- [分层测试与验证说明](./TEST_METHODOLOGY.md)
- [服务端规格（`crates/server`）](./SERVER_SPEC.md)
- [引擎规格（`crates/engine`）](./ENGINE_SPEC.md)
