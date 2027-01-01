# 安全策略与信任说明

感谢你关注 **贴吧 Prime (Tieba Prime)** 的安全。本文说明凭据如何保护、程序会连接哪些网络、发布产物如何验证，以及如何私密反馈漏洞。

## 报告安全漏洞

如果你发现了安全漏洞（例如凭据泄露风险、权限绕过、注入漏洞、误封风险或依赖漏洞等），**请勿直接提交公开 Issue**，以免影响其他用户。

由于 GitHub Private Vulnerability Reporting（Security Advisories 提交入口）当前可能未对外部开放，请通过以下方式联系维护者：

1. 在仓库公开渠道仅发送简短联系请求（例如请求建立私密沟通方式，**不要包含任何漏洞细节、PoC、真实 `BDUSS`/`STOKEN`、API Key 或个人隐私数据**），由维护者提供私密反馈通道（若仓库后续开启 Security Advisories，也可优先使用仓库 Security 标签页）。
2. 私密提交时请尽量附上：
   - 受影响的版本号或 Commit；
   - 最小复现步骤或 PoC（已脱敏）；
   - 预期影响范围与修复建议（如有）。

我们通常会在 **3–5 个工作日** 内确认收到报告并同步修复进展。

---

## 本地凭据保护

### 加密方式
- 账号 Cookie（`BDUSS`、`STOKEN`）、AI 模型 API Key 与敏感自定义请求头、通知渠道密钥/配置、巡检日志中的渠道敏感配置，都会先用 **AES-256-GCM** 加密再写入数据库（SQLite 或你自托管的 PostgreSQL），对应列名如 `accounts.bduss_enc`、`accounts.stoken_enc`、`model_providers.api_key_enc`、`notification_channels.secrets_enc`。实现见 `crates/server/src/crypto.rs`：256 位密钥由主密钥经 SHA-256 派生，每次加密使用随机 12 字节 Nonce，明文与密文均不会写日志或返回前端（接口只返回脱敏占位符或 `has_api_key` 布尔值）。
- 登录凭据、API Key 与数据库只保存在本机设备（或你自己部署的服务器）中，**不会上传到任何项目方服务器**。

### 主密钥放在哪里
- **桌面端**：首次启动时用系统随机数生成 32 字节（64 位十六进制）主密钥，保存在 Electron 用户数据目录的 `master.key`，Unix 下权限收紧为 `0600`（见 `apps/desktop/src/main/core-process/helpers.ts`）。
- **轻享版 / 独立服务端**：未显式设置 `--master-key` 或 `TIEBA_PRIME_MASTER_KEY` 时，首次启动会在数据目录生成随机 `master.key`（权限 `0600`，Unix），并通过 `hard_link` 原子落盘（见 `crates/server/src/cli.rs`）；已有数据库却找不到密钥时会直接停止，不会用错误密钥覆盖写入。
- **历史默认密钥迁移**：如果本地库里还有早期用内置默认密钥加密的记录，启动时检测到新主密钥会自动重加密迁移（见 `crates/server/src/state/init.rs` 与 `crates/server/src/db/settings_kv.rs`）。
- **云端自托管**：必须通过 `TIEBA_PRIME_MASTER_KEY` 设置至少 12 位且非模板值的强随机主密钥，否则服务拒绝以云端模式启动。

> 说明：主密钥文件与数据库保存在同一台机器上。AES-256-GCM 保护的是数据库文件、备份或日志被单独拿走时明文凭据不泄露；如果攻击者已能读取你的整个用户数据目录并拿到 `master.key`，就能解密库内凭据。因此请保护好系统账号与数据目录权限。

### 其他本地防护
- **防 DNS Rebinding**：本地免登录模式下会拒绝非回环（非 `localhost` / `127.0.0.1` / `[::1]`）的 `Host` 请求头（返回 `403`）。
- **防凭据重放**：切换模型提供商 `base_url` 或通知渠道目标端点 URL 时，除非同次请求提供了新凭据，否则会自动清空已存 API Key / 敏感请求头 / 密钥字段。
- **防登录限流伪造**：登录锁定默认忽略可伪造的 `X-Real-IP` / `X-Forwarded-For`，仅在显式设置 `TIEBA_PRIME_TRUST_PROXY=1` 时信任反代头。
- **进程锁隔离**：SQLite 运行锁按数据库文件名哈希隔离，避免同目录多实例/并行测试相互冲突。

### 数据保留与擦除
- **保留周期清理**：定期保留任务（及 `POST /api/system/retention/run`）会清理过期已处理待审项、旧 AI 对话记录/空会话及旧用户贴吧快照。
- **单用户隐私擦除**：`DELETE /api/privacy/users/{portrait}` 可删除指定用户在本地缓存的备注、曾用名、发言快照、归档、收藏及分析缓存。
- **账号删除级联清理**：删除账号时同步清理该账号关联的会话、AI 记忆、消息快照、签到日志与待审项；清空归档接口拒绝 `fid <= 0`。

---

## 联网边界与零遥测

贴吧 Prime **没有任何遥测、埋点统计、崩溃上报或中转服务器**，也不加载第三方统计脚本、字体 CDN 或广告 SDK。程序实际会访问的域名只有以下几类：

| 类别 | 目标 | 触发时机 |
| :--- | :--- | :--- |
| 百度贴吧与百度图片资源 | `tieba.baidu.com`、`tiebac.baidu.com`、`wapp.baidu.com`、`tiebapic.baidu.com`、`imgsa.baidu.com`、`imgsrc.baidu.com`、`tb-video.bdstatic.com`、`himg.bdimg.com`、`jump2.bdimg.com` 等贴吧官方域名及其 CDN | 浏览、登录、发帖回帖、吧务操作、加载头像与图片视频 |
| 你自行配置的 AI 模型接口 | OpenAI 兼容地址、Anthropic、Gemini、Ollama 等，地址与密钥由你在设置里填写 | 你主动发起 AI 对话、规则辅助、图片分析时 |
| GitHub Releases | `api.github.com/repos/ry-Adam/tieba-prime/releases/latest`、`github.com/ry-Adam/tieba-prime/releases/...`、`objects.githubusercontent.com`、`release-assets.githubusercontent.com` | 检查更新（启动后默认自动检查一次，可在「设置 → 更新」关闭）与下载你确认的更新包 / 校验文件时 |
| 你主动配置的通知渠道、远端知识包、模型目录与镜像 | 如 Webhook、邮件、Bark 等通知地址；自定义远端知识包同步地址；保存模型时的可选「刷新模型目录」（默认来源 `models.dev`）；更新设置中可选填写的镜像前缀 | 只有你填写或点击后才会请求 |
| 你主动点击打开的站外链接 | 帖子里的外链、贴吧短链（如 `dwz.cn`、`tb.cn` 等）或分享文案 | 仅在你主动点击打开或粘贴进搜索框解析时 |

- 内置的预设模型提供商模板只在界面上展示默认接口地址，**在你未添加并启用对应提供商前不会发起任何请求**。
- 站内所有数据（账号、配置、缓存、日志）都保存在本地数据库，项目方没有任何服务器可收集你的信息。

---

## 构建与签名验证

### GitHub Actions 构建来源证明（自 `v0.1.0` 起）

本项目所有正式发布产物都由本仓库公开的 GitHub Actions 工作流（`.github/workflows/release.yml`）在 GitHub 托管的环境中构建，并在发布时通过 `actions/attest-build-provenance` 为 `release-assets/*` 下的每个文件生成 SLSA 构建来源证明（Build Provenance），绑定仓库、Commit、工作流和文件 SHA-256。

下载任意产物后，用 GitHub CLI 验证（需要较新的 `gh` 版本）：

```bash
gh attestation verify TiebaPrime-<version>-win-x64-Setup.exe --repo ry-Adam/tieba-prime
```

验证通过表示该文件确实来自 `ry-Adam/tieba-prime` 的 GitHub Actions 构建，并且在发布后没有被替换。

### 完整性校验：SHA256SUMS.txt

每个 Release 都附带 `SHA256SUMS.txt`，包含该版本全部产物的 SHA-256：

```bash
# Linux / macOS
sha256sum -c SHA256SUMS.txt --ignore-missing
# 或只校验单个文件
grep "TiebaPrime-<version>-linux-x64.AppImage" SHA256SUMS.txt | sha256sum -c -
```

```powershell
# Windows PowerShell
Get-FileHash .\TiebaPrime-<version>-win-x64-Setup.exe -Algorithm SHA256
```

`SHA256SUMS.txt` 本身未经独立数字签名，只能检测下载损坏或与当前发布页不一致；要确认没有被仓库账号被盗后替换，请配合上方的 `gh attestation verify` 一起使用。

### Windows / macOS / Docker
- Windows 与 macOS 桌面包没有购买商业代码签名证书，因此首次运行会出现 SmartScreen / Gatekeeper 提示，请按 README 的「首次运行放行说明」在核对哈希与证明后手动放行。
- Docker 镜像在发布工作流中开启 `provenance: mode=max` 与 `sbom: true`，可在镜像仓库查看对应多架构 Digest 与 Provenance/SBOM 附件。

### Android 签名证书指纹

自 `v0.1.0` 起，所有 Android 正式发布 APK（`arm64-v8a` / `armeabi-v7a` / `x86_64`）统一使用同一个固定发布密钥签名，后续版本可直接覆盖升级。请用 SDK 自带的 `apksigner` 独立核对：

```bash
apksigner verify --print-certs TiebaPrime-<version>-android-arm64.apk
```

输出应包含以下证书信息：

| 项目 | 值 |
| :--- | :--- |
| 证书所有者 (DN) | `CN=Tieba Prime, OU=Release, O=ry-Adam, C=CN` |
| 算法 | `4096-bit RSA (SHA256withRSA)` |
| 有效期 | `2026-12-31` 至 `2054-05-18` |
| SHA-256 指纹 | `0F:52:72:1F:8F:FB:0E:57:FA:37:9F:7C:CF:57:DE:78:4A:D7:7F:37:18:31:8E:4E:40:A5:F8:EB:6C:55:B1:D3` |

如果安装包显示的指纹与此不一致，请不要安装。正式签名密钥只保存在维护者本地与 GitHub Actions Secrets 中；非 Tag 工作流用 `--allow-dev-signing` 生成的临时证书 APK 仅用于内部测试，不应分发。

### 自行从源码复核与本地构建

不信任任何预编译产物时，你可以固定到某个发布 Tag 自行构建并比对：

```bash
git clone --depth 1 --branch v<version> https://github.com/ry-Adam/tieba-prime.git
cd tieba-prime

# 1. 元数据、文档链接与密钥泄露检查
bash scripts/ci-check-release-meta.sh

# 2. 后端安全与功能测试
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash scripts/ci-check-db-migrations.sh
bash scripts/ci-check-api-compat.sh

# 3. 前端检查与构建
pnpm install
pnpm check:web
pnpm lint
pnpm build:web

# 4. 按需构建对应平台产物
bash scripts/build-lite.sh --linux
pnpm build:desktop:linux   # 或 build:desktop:win / build:desktop:mac
bash scripts/build-android.sh
```

构建脚本与发布工作流均公开在仓库中，欢迎自行审阅每一步。

---

## 版本不可变与安全更新策略

- **正式发布后的版本 Tag 永久不可变**：任何已发布的 Release Tag（如 `v0.1.0`、`v0.1.1`）及其下的全部产物都不会被删除、覆写或替换，发布工作流也会拒绝向已发布的 Tag 重复发布。
- **后续修复统一发新版本**：所有安全修复、功能改进和缺陷修正均按 [Semantic Versioning](https://semver.org/) 发布新版本（`v0.1.1`、`v0.1.2`……），不会修改旧版本内容。升级时请查看 [CHANGELOG.md](./CHANGELOG.md) 与对应 Release Notes。
- **支持的版本**：

| 版本 | 安全更新支持 |
| --- | --- |
| 最新 Release Tag | ✅ 支持 |
| 历史旧版本 | ⚠️ 不再更新，建议升级至最新版本 |

---

## 已落实的安全控制（按能力域）

### 1. 存储加密、本地访问与配置加固
- 见上方「本地凭据保护」与「其他本地防护」小节。

### 2. AI 权限控制、会话隔离与确认流
- **跨账号会话隔离**：`/api/assistant/chat` 与 `/api/assistant/chat/stream` 在加载或写入历史前均校验 `session_id` 归属账号，拒绝跨账号访问（`403`）。
- **AI 吧务写操作强制确认**：AI 助手触发的删帖、封禁、批量封禁、循环封禁等写操作均强制经过人工确认卡；即使对应能力域设为「直接执行」也会被 `requires_forced_confirm()` 降级为「需确认」，开启只读锁时完全禁止。
- **权限域严格映射**：禁用「吧务写入」权限时，AI 规则工具禁止创建或启用自动删帖/自动封禁规则（演练模式 `dry_run=true` 除外）；批量循环封禁（`create_batch_loop_ban`）归属 `LoopBanWrite`；`reply_thread` 等高危外发操作强制人工确认；AI 写操作校验吧务管辖权并拒绝重复处置已决议的待审项。
- **角色预设不越权**：角色卡与预设只能收紧权限，不能突破全局权限上限或只读锁；角色私有世界书不进入全局助手知识、历史分析与吧务巡检。
- **私信读取受控**：私信会话列表与聊天记录读取工具默认需经权限确认，不作为静默可读工具自动转发给外部模型。

### 3. 防误封与巡检安全
- **楼中楼精准删除**：巡检、人工复核与 AI 复核在删除楼中楼时均优先使用 `cid`（`cid.or(pid)`），防止误删无辜父楼层；客户端校验逻辑同时识别楼层 `pid` 与楼中楼 `cid`。
- **受保护目标全路径核验**：删帖/删楼与封禁路径均校验白名单、本人绑定账号（仅读取身份字段，避免无关账号密文损坏跳过校验）与本吧吧务名单；巡检拉取吧务名单失败时自动 fail-closed 降级为人工审核。
- **黑名单与批量风控**：添加黑名单拒绝本人账号与本地白名单用户；批量封禁在解析出真实 `portrait` 后二次去重、限制单批上限（200 条），并提供 `POST /api/batch-jobs/{id}/cancel` 取消接口；巡检自动处置失败转为人工审核后不再每轮重复重试写接口。

### 4. 外部模型数据传输与多模态安全
- **数据边界说明**：贴吧会话凭据（`BDUSS` / `STOKEN`）、主密钥与本地数据库仅保存在本机或你自托管服务器中，不会上传至项目方；但**你主动配置的外部大模型服务或通知渠道**会接收对应请求内容与附件（例如对话文本、工具查询结果、待审核内容或你附带的图片）。
- **集中出站脱敏**：所有发往外部模型的文本消息在统一出口执行凭据正则脱敏（擦除 `BDUSS`、`STOKEN`、`Bearer`、`sk-`、Cookie、密码等模式）；界面上下文 `sanitize_ui_context` 无论是否开启内嵌网页读取均递归剔除敏感字段与凭据模式；用户查询工具剥离私密本地备注（`local_note`）；读工具结果移除内联 `data:image/...` 大对象避免关键字段被截断。
- **多模态图片校验**：无论图片体积是否超过 800 KiB，均先解码校验完整性与尺寸上限，拒绝损坏/截断图片，并在任一边超过 1280px 时等比缩放重编码为 JPEG。

### 5. 双库迁移与契约一致性
- SQLite 与 PostgreSQL 迁移保持表与列结构一致（包括 `assistant_sessions.account_id` 及其索引与单账号回填）。
- `apps/web/src/lib/types/generated/*.ts` 与 `crates/domain` 的 `ts-rs` 导出定义保持零漂移。

---

## 本地验证命令

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
bash scripts/ci-check-release-meta.sh
bash scripts/ci-check-db-migrations.sh
bash scripts/ci-check-api-compat.sh
```

## 自托管部署建议

- 在公网服务器部署时，务必设置强随机 `TIEBA_PRIME_MASTER_KEY` 与管理密码/Token、启用 HTTPS 反向代理，并限制管理端口暴露范围。
- 仅在受控反向代理后面部署时才设置 `TIEBA_PRIME_TRUST_PROXY=1`。
- 仓库 `.gitignore` 已默认忽略 `.env`、`.env.*`、数据库文件与签名密钥；提 Issue 或 PR 时请确保日志、截图和配置文件均已脱敏。
