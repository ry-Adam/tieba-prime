<div align="center">
  <img src="assets/logo.png" width="104" height="104" alt="贴吧 Prime Logo" style="border-radius: 22px;" />

  <h1>贴吧 Prime</h1>

  <p>
    <a href="./LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-d4af37?style=flat-square" alt="License: AGPL-3.0" /></a>
    <img src="https://img.shields.io/badge/Rust-rustls_(no_OpenSSL)-222222?style=flat-square&logo=rust" alt="Rust + rustls" />
    <img src="https://img.shields.io/badge/Web-Svelte_5-ff3e00?style=flat-square&logo=svelte" alt="Svelte 5" />
    <img src="https://img.shields.io/badge/Desktop-Electron-47848f?style=flat-square&logo=electron" alt="Electron" />
    <img src="https://img.shields.io/badge/Android-Tauri-24c8db?style=flat-square&logo=tauri" alt="Tauri Android" />
  </p>

  <p>
    <strong>没有信息流广告的第三方贴吧客户端（桌面 / 浏览器 / Android），<br />带吧务工作台，也能导入酒馆角色卡，让 AI 助手陪你逛吧。</strong>
  </p>

  <p>
    <a href="https://github.com/ry-Adam/tieba-prime/releases/latest"><strong>下载最新版本</strong></a> ·
    <a href="./SECURITY.md"><strong>凭据加密与签名校验</strong></a> ·
    <a href="#界面截图">界面截图</a> ·
    <a href="#下载与选包">下载与选包</a> ·
    <a href="#首次运行放行说明">首次运行放行</a> ·
    <a href="#更多文档">更多文档</a>
  </p>
</div>

---

## 为什么用它

- **看帖清爽，没有信息流广告**：直接读取贴吧内容，支持图片、视频、楼中楼、私信与提醒，明暗双主题，常用列表离线可看。
- **吧务干活不误封**：待审箱、规则与巡检、批量封禁、循环封禁放进同一个工作台；循环封禁遇到对方已在别处被解封会自动暂停，AI 触发的删帖、封禁都必须经你点确认才会执行。
- **可以带角色卡逛吧**：内置默认「贴吧助手」，也支持自由导入你自己喜欢的酒馆角色卡、世界书与预设；AI 能结合当前帖子做总结、分析公开历史发言，还能帮你起草角色卡和世界书。

## 界面截图

以下截图全部由程序内置的离线演示数据（`--fixture-mode`）在本机实拍，不含任何真实账号信息。

| 桌面端 · 清清爽爽看推荐 | 桌面端 · 帖子与楼中楼 |
| :--- | :--- |
| ![桌面端首页](docs/assets/screenshots/desktop-home.webp) | ![桌面端帖子页](docs/assets/screenshots/desktop-thread.webp) |

| 吧务工作台 · 待审箱（带判断理由与封禁天数） | 吧务工作台 · 规则与巡检（词库、策略包、试跑） |
| :--- | :--- |
| ![待审箱](docs/assets/screenshots/desktop-moderation-inbox.webp) | ![规则与巡检](docs/assets/screenshots/desktop-moderation-rules.webp) |

**AI 助手陪逛** —— 边看帖边问助手，支持结合当前帖子上下文总结、答疑，并可导入自定义角色卡、世界书和预设：

![AI 助手陪逛](docs/assets/screenshots/desktop-assistant-chat.webp)

**移动端（390 × 844 竖屏）** —— 首页、贴吧与帖子页单独适配：

<p align="center">
  <img src="docs/assets/screenshots/mobile-home.webp" width="232" alt="移动端首页" />
  &nbsp;
  <img src="docs/assets/screenshots/mobile-forum.webp" width="232" alt="移动端贴吧页" />
  &nbsp;
  <img src="docs/assets/screenshots/mobile-thread.webp" width="232" alt="移动端帖子页" />
</p>

---

## 主要功能

**日常浏览**
- 首页推荐、关注贴吧、进吧看帖、楼中楼展开与排序，默认过滤信息流广告。
- 搜索框粘贴贴吧链接或分享文案即可识别并直达帖子、贴吧（Android 另可接收系统链接唤起）。
- 看帖支持热门 / 正序 / 倒序；看图器支持左右滑动与双指缩放，视频支持手势拖动进度。
- 内置 104 个贴吧常用表情图片，发帖、回帖与楼中楼里都能选用。
- 常用列表保存本地快照，重启后先显示缓存再后台刷新；点赞等互动先更新界面，请求失败回滚。
- 私信支持双向历史、图片与分享卡片；提醒覆盖回复、@、点赞与系统通知。
- 用户检索支持昵称、贴吧号、`portrait` 或本地曾用名，头像本地缓存。

**吧务工作台**
- 在用户档案抽屉里直接做跨吧封禁（1 / 3 / 10 / 30 / 90 天）、循环封禁、解封和本地备注，不用来回切页面。
- 待审箱聚合待审内容与申诉，展示判断依据、把握度和建议时长；操作日志、回收站、黑名单一并管理。
- 规则与巡检支持自定义策略、判定步骤、文本清洗、吧规词库与规则试跑，并配合分层黑话词库识别常见变体；建议先用演练模式（`dry_run`）回放验证再开启自动处置。
- 循环封禁保护：应用内手动解封或检测到对方在别处被解封时自动暂停续期并提醒确认；对方仍在封禁中则按实际到期时间延后 1 分钟补封。

**AI 助手与 RP 工坊**
- 内置 107 项结构化工具（查询、消息、吧务写操作等），兼容 OpenAI、Anthropic、Gemini 与 Ollama 协议，可另行配置多模态模型分析帖子配图。
- 内置默认角色为「贴吧助手」，同时支持导入并切换你自己的角色卡、世界书与预设。
- 角色卡支持导入 `.png`（CCv2 / CCv3）、`.json`、`.charx` / `.zip`、`.webp`，可导出 PNG 或 JSON；导出的 PNG 可把角色卡、世界书、绑定预设与清洗正则打包进一张图（`tpcard` 数据块仅贴吧 Prime 识别，同时保留酒馆可读的角色卡数据）。
- 世界书支持常驻、关键词触发与可选的模糊召回（本地 BM25，带防误触），支持 `sticky` / `cooldown` / `delay` 计时与 token 预算上限。
- 来自贴吧的帖子、回复、昵称、签名等进入模型前都会加上边界标签隔离；预设只能收紧权限，不能突破全局权限或只读锁。
- 所有吧务写操作（删帖、封禁、批量封禁、循环封禁等）都强制经过人工确认卡，即使对应能力域设为「直接执行」也会被降级为「需确认」（只读锁开启时完全禁止）。

**AI 助手讨论区**

欢迎到 [GitHub Discussions](https://github.com/ry-Adam/tieba-prime/discussions) 分享角色卡、世界书、预设和陪逛玩法，发帖前可先看看[置顶说明](https://github.com/ry-Adam/tieba-prime/discussions/1)。上传附件前请检查，**切勿包含 `BDUSS`、`STOKEN`、Cookie、API Key 或本地路径**；别人的卡和世界书会影响模型行为，导入前请先浏览内容。

---

## 下载与选包

前往 **[GitHub Releases](https://github.com/ry-Adam/tieba-prime/releases/latest)** 下载，页面同时附带 `SHA256SUMS.txt` 和每个产物的构建来源证明。

| 你的设备 | 推荐下载文件 | 说明 |
| :--- | :--- | :--- |
| Windows 10/11 (x64) | `TiebaPrime-<version>-win-x64-Setup.exe` | 安装版（推荐）；也可用 `.zip` 解压到固定目录运行 |
| Windows 10/11 (ARM64) | `TiebaPrime-<version>-win-arm64-Setup.exe` | 另有 `.zip` 解压版 |
| macOS（Apple Silicon / Intel） | `TiebaPrime-<version>-macos-arm64.dmg` / `macos-x64.dmg` | M 系列或 Intel 芯片 |
| Linux（x64 / arm64） | `TiebaPrime-<version>-linux-x64.deb` 或 `.AppImage` | Debian / Ubuntu 装 `.deb`，其余可用 `.AppImage` |
| Android | `TiebaPrime-<version>-android-arm64.apk` | `arm64-v8a`；旧 32 位设备选 `armv7`，模拟器选 `x86_64` |
| 只想用浏览器（免 Electron） | `TiebaPrime-<version>-Lite-win-x64.exe` / `-linux-x64.tar.gz` | 单文件本地服务，启动后用系统浏览器打开（另有 win-arm64、linux-arm64、macos-arm64、macos-x64） |

- **Windows Portable 提示**：`*-Portable.exe` 每次启动都会向临时目录释放组件，更容易被杀毒软件误报；日常请优先用 `*-Setup.exe` 或 `*-win-*.zip`。
- **Android 升级**：自 `v0.1.0` 起 APK 统一使用固定发布密钥签名，后续版本可直接覆盖升级，无需卸载。证书指纹见 [SECURITY.md](./SECURITY.md#android-签名证书指纹)，可用 `apksigner verify --print-certs` 自行核对。
- **Windows / macOS 未购买商业签名证书**：首次运行可能触发系统提示，请按下方「首次运行放行说明」操作。
- **核对下载完整性**：先比对 `SHA256SUMS.txt`，再用 `gh attestation verify <文件> --repo ry-Adam/tieba-prime` 验证该文件确实来自本仓库的 GitHub Actions 构建。详见 [SECURITY.md](./SECURITY.md#构建与签名验证)。

---

## 首次运行放行说明

### Windows SmartScreen 放行说明

项目未购买商业 OV/EV 代码签名证书，首次运行安装包或启动程序时可能出现“Windows 已保护你的电脑”蓝色提示框：

1. 先按 [Windows 安全软件误报与启动排查指南](docs/guides/windows-antivirus-faq.md) 使用 `Get-FileHash` 或 `certutil -hashfile` 核对 `SHA256SUMS.txt` 中的 SHA-256 校验值，也可用 `gh attestation verify` 验证来源。
2. 确认无误后，在 SmartScreen 提示框中点击「**更多信息**」→「**仍要运行**」。
3. 若被火绒、360、腾讯电脑管家或 Microsoft Defender 隔离，请按上述指南在隔离区恢复并将**安装目录**加入信任区，**不要关闭安全软件的整体防护**。

### macOS Gatekeeper 放行说明

项目未购买 Apple Developer ID 签名与公证，首次打开 `.dmg` 或应用时 macOS 可能提示“无法验证开发者”或“已损坏”：

1. 先在终端运行 `shasum -a 256 TiebaPrime-<version>-macos-<arch>.dmg`，与发布页 `SHA256SUMS.txt` 逐字核对。
2. 将应用拖入「应用程序」目录后，在 Finder 中按住 `Control` 点击（或右键）`Tieba Prime.app` → 选择「**打开**」，或在「系统设置 → 隐私与安全性」中点击「**仍要打开**」。
3. 若系统仍提示无法打开（例如部分 macOS 版本的隔离属性限制），确认哈希无误后可执行：
   ```bash
   xattr -dr com.apple.quarantine "/Applications/Tieba Prime.app"
   ```

---

## 安全与信任

完整说明见 **[SECURITY.md](./SECURITY.md)**，这里只列要点：

- **凭据只存在本机**：`BDUSS` / `STOKEN`、AI API Key、通知渠道密钥都只保存在本机 SQLite（或你自托管的数据库）中，使用 AES-256-GCM 加密；本地主密钥保存在你的用户数据目录（`master.key`，Unix 下权限 `0600`），不会上传到任何项目方服务器。
- **没有遥测**：除访问百度贴吧官方域名、你自行配置的 AI 模型接口（以及主动配置的通知渠道 / 镜像前缀）、检查更新时访问 GitHub Releases API 之外，没有统计、遥测或任何中转服务器。自动检查更新可在设置中关闭。
- **可独立验证**：自 `v0.1.0` 起 GitHub Actions 会为每个发布产物生成构建来源证明，可用 `gh attestation verify` 核对；Android 固定发布证书的 SHA-256 指纹也公开写在 SECURITY.md 中。
- **版本发布后永不覆写**：正式发布的版本 Tag 永久不可变，后续修复与改进一律按 SemVer 发布新版本（`v0.1.1`、`v0.1.2`…），不会在旧 Tag 下替换文件。需要旧版本请直接从 Releases 下载对应 Tag 的产物。
- **漏洞反馈**：请勿公开提 Issue，按 [SECURITY.md](./SECURITY.md#报告安全漏洞) 中的私密渠道联系维护者。

---

<details>
<summary><strong>进阶：从源码构建与本地开发</strong></summary>

### 环境要求
- **Rust**：1.88+（Edition 2024，代码使用 `let_chains`；Docker 镜像使用 `rust:1.94-bookworm`），无需 OpenSSL 开发库
- **Node.js**：22+
- **pnpm**：10+

### 本地源码运行（Web + Rust 服务）

```bash
# 安装依赖
pnpm install

# 终端 1：启动后端服务（显式指定 --port 18765 以匹配 Vite /api 代理）
# 不加 --port 时，未启用 embed-web 的开发模式默认监听 127.0.0.1:38123；启用 embed-web 时默认 18765
cargo run -p tieba-prime -- --port 18765

# 终端 2：启动前端开发服务器（/api 自动代理至 http://127.0.0.1:18765）
pnpm dev:web
```

只想验证静态构建产物可运行 `pnpm build:web` 生成 `apps/web/dist`。常见的 Rust 测试、前端检查与质量门禁：

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm check:web
pnpm lint
bash scripts/quality-gate.sh
```

### 构建单文件轻享版（Lite）

```bash
# Linux x64 轻享压缩包（默认）
bash scripts/build-lite.sh --linux

# 交叉构建 Windows x64 轻享单文件（需 x86_64-pc-windows-gnu 与 mingw-w64）
bash scripts/build-lite.sh --windows
```

### 构建桌面端（Electron）

```bash
pnpm build:desktop:linux   # Linux（AppImage / DEB）
pnpm build:desktop:win     # Windows x64
pnpm build:desktop:mac     # macOS（发布工作流构建 arm64 与 x64 .dmg）
```

### 构建 Android APK

```bash
bash scripts/build-android.sh
```

需预先配置 `ANDROID_HOME`（默认读取 `$HOME/Android/Sdk`）、Java 以及 Rust Android 编译目标。正式发布签名密钥仅保存在维护者本地与 GitHub Actions Secrets 中；非 Tag 构建如使用 `--allow-dev-signing` 生成的临时证书 APK 请勿分发。

</details>

<details>
<summary><strong>进阶：Docker 自托管部署（7×24 云端运行）</strong></summary>

```bash
cp deploy/.env.example deploy/.env
# 编辑 deploy/.env，设置 TIEBA_PRIME_MASTER_KEY 与 TIEBA_PRIME_ADMIN_PASSWORD
# 若需从自定义域名跨域访问，请同时配置 TIEBA_PRIME_ALLOWED_ORIGINS

docker compose -f deploy/docker-compose.yml up -d --build
```

默认服务端口由 `deploy/.env` 中的 `TIEBA_PRIME_PORT`（默认 `18765`）控制。如要启用 PostgreSQL，可在同一 compose 文件中配合 `--profile postgres` 使用。

主要环境变量（完整模板见 `deploy/.env.example`）：

| 变量 | 说明 |
| :--- | :--- |
| `TIEBA_PRIME_BIND_ADDR` | 监听地址，默认 `127.0.0.1`，公网部署建议放在 HTTPS 反向代理之后 |
| `TIEBA_PRIME_PORT` | 服务端口，默认 `18765` |
| `TIEBA_PRIME_DATABASE_URL` | 数据库地址；默认 `sqlite:///data/tieba_prime.db?mode=rwc`，也可填 PostgreSQL 连接串 |
| `TIEBA_PRIME_MASTER_KEY` | **必填**，凭据加密主密钥，至少 12 位且不能使用模板默认值，建议 32 位以上随机字符串 |
| `TIEBA_PRIME_ADMIN_PASSWORD` | **必填**，云端登录密码 |
| `TIEBA_PRIME_ALLOWED_ORIGINS` | 允许的浏览器跨域来源，逗号分隔 |
| `TIEBA_PRIME_TRUST_PROXY` | 仅在受控反向代理之后才设为 `1`，否则登录限流不信任转发头 |
| `TIEBA_PRIME_FIXTURE_MODE` | 离线演示回放模式，正式部署保持 `false` |
| `RUST_LOG` | 日志级别，默认 `info` |

</details>

<details>
<summary><strong>进阶：多端架构、已知限制与测试边界</strong></summary>

### 跨端架构
- **共享 Rust 核心**：基于 `rustls` TLS 栈（不依赖 `openssl` / `openssl-sys` / `native-tls`；SQLite 使用 `libsqlite3-sys` 捆绑 C 实现），统一支撑 Web 前端、桌面端（Electron）、单文件轻享版、Android 端（Tauri 内嵌核心，运行在 `127.0.0.1:0`）与 Docker 自托管部署。
- **类型同步**：共享模型定义在 `crates/domain`，通过 `ts-rs` 导出到 `apps/web/src/lib/types/generated/`。
- **Electron 桌面版与轻享版**：桌面端通过独立 Cookie `partition` 实现多账号隔离内嵌浏览器，用于百度网页登录和人机验证；受 Chromium 运行时影响，桌面安装包约 83–123 MB。若只想要浏览器界面，可用内嵌前端资源的单文件轻享版（各平台体积以发布页为准）。
- **Android 后台保活**：提供可选的静音常驻通知、息屏暂停刷新、`JobScheduler` 与心跳闹钟拉活、开机恢复、下拉快捷磁贴及国产 ROM 省电设置跳转。受系统后台清理策略影响仍可能被回收；如需长时间无人值守巡检、循环封禁或定时签到，建议用 Docker / VPS 或常开的桌面端。
- **已知限制**：项目依赖百度贴吧现有网页与客户端接口，上游协议、风控策略或隐私设置调整可能导致部分功能受限或失效；自动巡检与 AI 总结仅供参考，需结合人工复核。

### 测试与验证边界

公开 CI 门禁与本地真号验收严格分开，详见 [分层测试与验证说明](docs/TEST_METHODOLOGY.md)：

| 类别 | 入口 | 验证范围 | 是否连接真实贴吧 / 线上 LLM |
| :--- | :--- | :--- | :--- |
| GitHub CI 自动门禁 | `.github/workflows/ci.yml` | Rust Clippy 与工作区测试、依赖纯净度、前端 lint/类型/单测/构建、Playwright Fixture E2E、Electron 真窗口、Docker 健康检查、Windows 交叉编译与迁移兼容性 | 否（本地 Mock OpenAI 与 fixture 数据） |
| Android 模拟器 CI | `.github/workflows/android-emulator.yml` | x86_64 KVM 模拟器运行调试插桩测试与 R8 Release 启动冒烟 | 否 |
| 覆盖率门禁 | `.github/workflows/coverage.yml` | Web / 桌面端 Node 覆盖率与 Rust `cargo-llvm-cov` 下限 | 否 |
| 发版前本地只读真号验收 | `tests/real-smoke/mobile-touch-ime.mjs` | 移动端触控与半屏软键盘布局；要求 `TIEBA_PRIME_TEST_GUARD=1`，默认拦截写请求 | 仅维护者本机，绝不在公开 CI 运行 |
| 发版前本地写操作冒烟 | `crates/tieba/tests/smoke_real_tieba.rs` | 专用测试吧与小号验证封禁 / 解封 | 仅维护者本机，绝不在公开 CI 运行 |

### 项目结构

```text
tieba-prime/
├── crates/
│   ├── domain/          # 共享领域模型（ts-rs 导出 TypeScript 类型）
│   ├── engine/          # 文本清洗、词库匹配、规则巡检、LLM 适配、AI 助手与通知调度
│   ├── tieba/           # 贴吧协议客户端与数据解析（rustls）
│   └── server/          # Axum HTTP/WebSocket 服务与 SQLite/PostgreSQL 存储
├── apps/
│   ├── web/             # Svelte 5 + TypeScript 前端界面
│   ├── desktop/         # Electron 桌面客户端外壳（Linux / Windows / macOS）
│   └── mobile/          # Tauri 2 Android 移动端工程
├── deploy/              # Dockerfile、docker-compose.yml 与环境变量模板
├── scripts/             # 质量门禁、轻享版、桌面端与 Android 构建脚本
├── tests/               # 离线黄金评测用例、fixture 数据与 E2E 测试
├── docs/                # 截图、接口契约、引擎/服务说明与排查文档
└── assets/              # 品牌图标资源
```

</details>

---

## 更多文档

- [安全策略与信任说明（凭据加密、联网边界、签名校验、漏洞反馈）](SECURITY.md)
- [接口契约摘要（REST + WebSocket）](docs/API_CONTRACT.md)
- [服务端架构说明](docs/SERVER_SPEC.md)
- [规则与助手引擎说明](docs/ENGINE_SPEC.md)
- [用户检索与足迹分布说明](docs/USER_DOSSIER_SPEC.md)
- [分层测试与验证说明](docs/TEST_METHODOLOGY.md)
- [Windows 安全软件误报与启动排查指南](docs/guides/windows-antivirus-faq.md)
- [贡献指南](CONTRIBUTING.md)
- [更新日志](CHANGELOG.md)

---

## 安全与免责声明

- **数据存储位置**：贴吧 Prime 不提供中心化账号托管服务，账号会话、配置与数据库保存在你的本地设备或你自行部署的服务器中。默认情况下不向第三方上传账号凭据；若你主动配置了外部模型服务商、通知渠道、远程词库同步地址或更新镜像前缀，相关请求会按你的配置发送至对应服务。
- **凭据安全**：请勿将 `BDUSS`、`STOKEN`、API Key、`.env` 或签名密钥提交到代码仓库或公开分享。
- **合规使用**：本工具仅供学习交流、个人浏览辅助与合规吧务管理使用。请遵守百度贴吧社区规范及相关法律法规，因使用不当导致的账号风险或法律责任由使用者自行承担。
- **无关联声明**：本项目为独立开源项目，与百度公司及百度贴吧官方无隶属、合作或背书关系。

---

## 开源协议

本项目采用 **[GNU Affero General Public License v3.0 (AGPL-3.0)](./LICENSE)** 协议开源。

你可以自由使用、研究、修改和分发本项目代码，但在分发修改版本或通过网络向他人提供基于本项目的服务时，须同样以 AGPL-3.0 协议公开对应源代码并保留原版权声明。
