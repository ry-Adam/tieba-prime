<div align="center">
  <img src="assets/logo.png" width="112" height="112" alt="贴吧 Prime Logo" style="border-radius: 22px;" />

  <h1>贴吧 Prime (Tieba Prime)</h1>

  <p>
    <a href="./LICENSE"><img src="https://img.shields.io/badge/license-AGPL--3.0-d4af37?style=flat-square" alt="License: AGPL-3.0" /></a>
    <img src="https://img.shields.io/badge/Rust-rustls_(no_OpenSSL)-222222?style=flat-square&logo=rust" alt="Rust + rustls" />
    <img src="https://img.shields.io/badge/Web-Svelte_5-ff3e00?style=flat-square&logo=svelte" alt="Svelte 5" />
    <img src="https://img.shields.io/badge/Desktop-Electron-47848f?style=flat-square&logo=electron" alt="Electron" />
    <img src="https://img.shields.io/badge/Android-Tauri-24c8db?style=flat-square&logo=tauri" alt="Tauri Android" />
  </p>

  <p>
    <strong>干净好用的跨平台百度贴吧客户端（桌面 / Web / Android），带吧务工具和可导入酒馆角色卡的 AI 助手。</strong>
  </p>

  <p>
    <a href="https://github.com/ry-Adam/tieba-prime/releases/latest"><strong>前往 GitHub Releases 下载最新版本</strong></a>
  </p>

  <p>
    <a href="#下载与选包">下载与选包</a> ·
    <a href="#首次运行放行说明">首次运行放行</a> ·
    <a href="#本版重点">本版重点</a> ·
    <a href="#主要功能">主要功能</a> ·
    <a href="#ai-助手与-rp-工坊">AI 与 RP 工坊</a> ·
    <a href="#ai-助手讨论区与分享生态">讨论与分享</a> ·
    <a href="#快速开始">快速开始</a> ·
    <a href="#测试与验证边界">测试与验证边界</a> ·
    <a href="#安全与免责声明">安全与免责声明</a>
  </p>
</div>

---

## 本版重点

- **客户端体验**：贴吧链接智能识别与直达、跨重启本地缓存、图片与视频手势、热门 / 正序 / 倒序看帖、明暗双主题。
- **吧务安全**：循环封禁遇到解封自动暂停，敏感写操作需人工确认。
- **[AI 助手与 RP 工坊](#ai-助手与-rp-工坊)**：角色卡、世界书、预设、写卡工坊，支持整卡 PNG 导入导出。
- **[讨论与分享](#ai-助手讨论区与分享生态)**：交流角色卡、世界书、预设与使用经验。

---

## 下载与选包

以下文件名以 **`v0.1.0`** 为例，后续版本请将 `0.1.0` 替换为实际版本号，或直接前往 [GitHub Releases](https://github.com/ry-Adam/tieba-prime/releases/latest) 下载：

| 你的设备 / 使用方式 | 推荐下载文件 | 说明 |
| :--- | :--- | :--- |
| Windows 10/11 (x64) | `TiebaPrime-0.1.0-win-x64-Setup.exe` | 安装版（推荐）；不想安装请改用 `TiebaPrime-0.1.0-win-x64.zip` 解压到固定目录运行 |
| Windows 10/11 (ARM64) | `TiebaPrime-0.1.0-win-arm64-Setup.exe` | ARM 设备安装版（另有 `.zip` 解压版） |
| macOS (Apple Silicon) | `TiebaPrime-0.1.0-macos-arm64.dmg` | M1/M2/M3/M4 系列 Mac |
| macOS (Intel) | `TiebaPrime-0.1.0-macos-x64.dmg` | Intel 芯片 Mac |
| Linux (x64, Debian/Ubuntu) | `TiebaPrime-0.1.0-linux-x64.deb` | 也可下载 `TiebaPrime-0.1.0-linux-x64.AppImage`（另有 `arm64` 版） |
| Android（绝大多数手机） | `TiebaPrime-0.1.0-android-arm64.apk` | `arm64-v8a`；旧 32 位设备选 `armv7`，模拟器选 `x86_64` |
| 只要浏览器轻享版（无 Electron） | `TiebaPrime-0.1.0-Lite-win-x64.exe` / `TiebaPrime-0.1.0-Lite-linux-x64.tar.gz` | 内嵌网页资源的单文件服务，启动后打开系统浏览器（另有 `win-arm64`、`linux-arm64`、`macos-arm64`、`macos-x64`） |

> - **Windows Portable 提示**：`*-Portable.exe` 每次启动都会向临时目录释放组件，更容易被杀毒软件误报；日常使用建议优先选择 `*-Setup.exe` 或 `*-win-*.zip`。
> - **签名与校验**：Android 发布包使用固定发布密钥签名，后续版本可直接覆盖升级；Windows 与 macOS 发布包未购买商业签名证书；同时提供未经独立数字签名的 `SHA256SUMS.txt` 供核对下载完整性。

---

## 首次运行放行说明

### Windows SmartScreen 放行说明

项目未购买商业 OV/EV 代码签名证书，首次运行安装包或启动程序时可能出现“Windows 已保护你的电脑”蓝色提示框：

1. 先按 [Windows 安全软件误报与启动排查指南](docs/guides/windows-antivirus-faq.md) 使用 `Get-FileHash` 或 `certutil -hashfile` 核对 `SHA256SUMS.txt` 中的 SHA-256 校验值。
2. 确认哈希一致后，在 SmartScreen 提示框中点击「**更多信息**」→「**仍要运行**」。
3. 若被火绒、360、腾讯电脑管家或 Microsoft Defender 隔离，请按上述指南在隔离区恢复并将**安装目录**加入信任区，**不要关闭安全软件的整体防护**。

### macOS Gatekeeper 放行说明

项目未购买 Apple Developer ID 签名与公证，首次打开 `.dmg` 或应用时 macOS 可能提示“无法验证开发者”或“已损坏”：

1. 先在终端运行 `shasum -a 256 TiebaPrime-<version>-macos-<arch>.dmg`，与发布页 `SHA256SUMS.txt` 逐字核对。
2. 将应用拖入「应用程序」目录后，在 Finder 中按住 `Control` 点击（或右键）`Tieba Prime.app` → 选择「**打开**」，或在「系统设置 → 隐私与安全性」中点击「**仍要打开**」。
3. 若系统仍提示无法打开（例如部分 macOS 版本隔离属性限制），确认哈希无误后可执行：
   ```bash
   xattr -dr com.apple.quarantine "/Applications/Tieba Prime.app"
   ```

---

## 主要功能

### 日常浏览
- **基础浏览与互动**：支持首页推荐、关注贴吧、进吧看帖、楼中楼展开与排序，默认过滤信息流广告。
- **贴吧常用表情**：内置 104 个常用表情图片资源（`apps/web/public/emoticons/`），供发帖、回帖与楼中楼显示和选择。
- **链接直达**：在搜索框粘贴贴吧链接或分享文案即可识别并打开帖子、贴吧等页面（Web / 桌面 / Android 共用解析逻辑）；Android 另可接收系统的贴吧链接唤起。
- **本地缓存**：常用列表会保存本地快照，重启后先显示缓存内容，再在后台刷新。
- **看帖与媒体**：帖子支持热门 / 正序 / 倒序排列；看图器支持左右滑动切换与双指缩放，视频支持手势拖动进度。
- **外观**：明 / 暗双主题，移动端单独适配。
- **加载与互动反馈**：点赞等常用互动先更新本地状态再与服务端同步（请求失败时回滚）；进帖切换复用列表预览内容并配合骨架屏，减少加载过程中的版面抖动。
- **私信与提醒**：支持双向私信历史展示、图片与分享卡片渲染，以及回复、@、点赞和系统通知。
- **用户检索与头像缓存**：支持按昵称、贴吧号、`portrait` 或本地曾用名查询用户，并缓存头像以减少重复请求。

### 吧务工作台
- **跨吧处置入口**：在用户档案抽屉内提供跨吧封禁（1/3/10/30/90 天）、循环封禁、解封与本地备注操作，不必在多个页面间反复跳转。
- **申诉、日志与回收站**：支持查询吧务操作日志、处理解封申诉、恢复被删内容与管理黑名单。
- **规则与自动巡检**：支持自定义策略方案、判定步骤、文本清洗、吧规词库与规则试跑，配合分层词库辅助识别常见违规与广告变体；自动判定可能出现误判或漏判，建议先使用演练模式（`dry_run`）回放验证。
- **循环封禁解除保护**：应用内解封，或检测到目标已在别处（手动、申诉等）被解封时，自动暂停续期并提醒你确认是否继续；目标仍在封禁中时，按实际到期时间延后 1 分钟补封。

### 按能力域配置权限的 AI 助手
- **工具目录与动态发现**：内置 107 项结构化工具（覆盖只读查询、消息与吧务写操作等），并支持按需发现可用工具。
- **多协议模型配置**：兼容 OpenAI、Anthropic、Gemini 与 Ollama 协议，支持配置多模态看图模型分析帖子配图。
- **用户历史分析与批量协作**：辅助汇总用户公开历史发言与活跃时段（基于 IP 属地推断，结果受公开范围和接口限制影响）；支持批量采集候选账号，通过可勾选的确认卡在人工复核后执行操作。
- **隔离边界与确认机制**：来自贴吧的帖子、回复、昵称、签名及远端补充指引在进入模型前都会经过边界标签隔离（`<untrusted_data>`）。**AI 助手触发的所有吧务写操作（删帖、封禁、批量封禁、循环封禁等）均强制经过人工确认卡批准**——即使对应能力域设为「直接执行」，`crates/engine/src/assistant/confirm.rs` 中的 `requires_forced_confirm()` 仍会将其降级为「需确认」（开启只读锁时则完全禁止写操作）。

### AI 助手与 RP 工坊

兼容 SillyTavern（酒馆）角色卡生态。内置角色是一个能联网、陪你逛吧的助手：可以结合当前浏览的页面总结长帖、分析用户公开发言、辅助吧务，也可以换成别的角色。

- **内置角色**：默认是「贴吧助手」；另附可选的「牧濑红莉栖 (Amadeus)」角色卡（含 332 条世界书，不会默认启用，其预设会注入当天日期），可在设置的可搜索下拉框里随时切换。
- **角色卡导入导出**：支持导入 `.png`（CCv2 / CCv3）、`.json`、`.charx` / `.zip`、`.webp`；可导出 PNG 或 JSON。贴吧 Prime 的整卡 PNG（`tpcard` 数据块）能把角色卡、世界书、绑定预设与清洗正则打包进一张图，同时附带酒馆可读的角色卡数据（`tpcard` 专有部分仅贴吧 Prime 识别）。
- **世界书召回**：支持常驻、关键词触发，以及可选开启的 🟣 模糊召回（本地 BM25，带多层防误触）；支持 `sticky` / `cooldown` / `delay` 按轮计时与 token 预算上限。
- **权限与隔离**：预设只能收紧权限，不能突破全局权限上限或只读锁；角色私有世界书不进入全局助手知识、历史分析与吧务巡检。
- **思考过程显示**：预设与全局两级设置可折叠或隐藏模型的思考内容，流式输出时同步过滤 `<think>` / `<thinking>` / `<thought>` 标签，减少角色扮演出戏。
- **写卡工坊**：直接让助手帮你起草并保存角色卡、编写世界书条目。

模型需自行配置服务商与 API Key；生成内容可能出错，吧务决定请人工复核。

### 跨端架构与适用边界
- **共享 Rust 核心**：基于 `rustls` TLS 栈（不依赖 `openssl` / `openssl-sys` / `native-tls`；SQLite 使用 `libsqlite3-sys` 捆绑 C 实现），统一支撑 Web 前端、桌面端（Electron）、单文件轻享版 `TiebaPrime-<version>-Lite`、Android 端（Tauri 内嵌核心）与 Docker 自托管部署，并提供基于 GitHub Releases 的版本检查与校验提示。
- **类型同步**：共享请求/响应与领域模型定义在 `crates/domain`，通过 `ts-rs` 导出 TypeScript 类型到 `apps/web/src/lib/types/generated/`，减少前后端重复定义与字段漂移。
- **架构权衡说明**：
  - **Electron 桌面版与轻享版**：完整桌面端使用 Electron，通过独立 Cookie `partition` 实现多账号隔离内嵌浏览器，用于百度网页登录和人机验证；受 Chromium 运行时影响，桌面安装包约 83–123 MB（如 Linux DEB 约 83 MB、Windows 安装包/便携版约 90–91 MB、AppImage 约 120 MB、Windows ZIP 约 123 MB）。若仅需在系统浏览器中使用，可选择内嵌前端静态资源的单文件轻享版 `TiebaPrime-<version>-Lite`（GitHub Release `v0.1.0` 实测 Windows x64 约 30.9 MiB、arm64 约 27.9 MiB，Linux x64 压缩包本地构建约 11.2 MiB，各版本实际大小以发布页为准）。
  - **Android 端**：Rust 核心以动态库方式随 App 同进程运行在 `127.0.0.1:0`，发布构建包含 `arm64`、`armv7` 与 `x86_64` 三种架构 APK。登录流程包含 `tieba.baidu.com` `STOKEN` SSO 同步，并提供可选的本地后台保活（`specialUse` 静音常驻通知、息屏暂停刷新、通过 JNI 读取状态摘要以避免本地 HTTP 轮询、`JobScheduler(setPersisted=true)` 与心跳闹钟拉活、`PatrolBootReceiver` 开机恢复、下拉快捷磁贴及国产 ROM 自启动/省电白名单跳转）。受国产 Android 系统后台清理与省电策略限制，仍可能出现进程被回收或巡检中断；如需长时间无人值守运行自动巡检、循环封禁或定时签到，建议使用 Docker / VPS 部署或常开的桌面端。
- **已知限制**：本项目依赖百度贴吧现有网页与客户端接口，上游协议、风控策略或隐私设置调整均可能导致部分功能受限或失效；自动巡检与 AI 辅助总结仅供参考，需结合人工复核。

---

## AI 助手讨论区与分享生态

欢迎在 **[GitHub Discussions](https://github.com/ry-Adam/tieba-prime/discussions)** 分享资源和使用经验。发帖前可先阅读[置顶生态指南](https://github.com/ry-Adam/tieba-prime/discussions/1)。

| 板块 | 分享什么 | 怎么参与 |
| :--- | :--- | :--- |
| **角色卡分享** | 导出的角色卡 | 推荐整卡 `.png`（`tpcard`，兼容酒馆 CCv3），也可用 `.json` 或 `.charx`；附上简介、适用场景和推荐模型 |
| **世界书与预设** | 吧规词库、主题世界书、对话与采样预设 | 说明触发方式（含是否开启 🟣 模糊召回）、token 预算和适配模型 |
| **AI 助手与写卡交流** | 陪逛玩法、写卡方法、模型适配与踩坑经验 | 发帖时写清版本、运行端和模型，方便复现 |
| **Show and tell** | 用法展示、搭配心得和社区作品 | 简述使用场景和配置，方便他人参考 |

Discussions 的附件类型有限制：`.png` 可直接拖入（请用原图上传并下载验证能否导入），其他格式如无法直接上传，请打包成 `.zip`，或放在你自己的仓库里贴链接。

**分享礼仪与隐私安全**

- 只分享你有权分享的内容；改编他人作品请注明来源与作者。
- 不发布人身攻击、真实个人隐私、违法或引战内容，不冒充真人。
- 上传前检查文件和截图，**切勿包含 `BDUSS`、`STOKEN`、Cookie、API Key**，也别带上私信、账号信息或本地路径。整卡 PNG 内嵌的文字看图是看不出来的，请在导出前检查角色卡、世界书和预设内容。
- 别人的卡和世界书会影响模型行为，导入前请先浏览内容。

---

## 快速开始

### 环境要求（源码开发）
- **Rust**：1.88+（Edition 2024，代码使用 `let_chains`；Docker 镜像使用 `rust:1.94-bookworm`），无需 OpenSSL 开发库
- **Node.js**：22+
- **pnpm**：10+

### 1. 本地源码运行（Web + Rust 服务）

```bash
# 安装依赖
pnpm install

# 终端 1：启动后端服务（显式指定 --port 18765 以匹配 Vite /api 代理）
# 说明：不加 --port 时，未启用 embed-web 特性的开发模式默认监听 127.0.0.1:38123；启用 embed-web 时默认 18765
cargo run -p tieba-prime -- --port 18765

# 终端 2：启动前端开发服务器（/api 自动代理至 http://127.0.0.1:18765）
pnpm dev:web
```

> 若只想在本地验证静态构建产物，可运行 `pnpm build:web` 生成 `apps/web/dist`。

### 2. Docker 自托管部署（7×24 云端运行）

```bash
cp deploy/.env.example deploy/.env
# 编辑 deploy/.env，设置 TIEBA_PRIME_MASTER_KEY 与 TIEBA_PRIME_ADMIN_PASSWORD
# 若需从自定义域名跨域访问，请同时配置 TIEBA_PRIME_ALLOWED_ORIGINS

docker compose -f deploy/docker-compose.yml up -d --build
```

默认服务端口由 `deploy/.env` 中的 `TIEBA_PRIME_PORT`（默认 `18765`）控制。如要启用 PostgreSQL，可在同一 compose 文件中配合 `--profile postgres` 使用。

### 3. 构建单文件轻享版（Lite）

```bash
# 构建 Linux x64 轻享压缩包（默认）
bash scripts/build-lite.sh --linux

# 交叉构建 Windows x64 轻享单文件（需 x86_64-pc-windows-gnu 与 mingw-w64）
bash scripts/build-lite.sh --windows
```

### 4. 构建桌面端（Electron）

```bash
# Linux (AppImage / DEB)
pnpm build:desktop:linux

# Windows (x64)
pnpm build:desktop:win

# macOS（发布工作流构建 arm64 与 x64 .dmg）
pnpm build:desktop:mac
```

> Windows 首次安装或运行若遇到安全软件误报，请查阅 [Windows 安全软件误报与启动排查指南](docs/guides/windows-antivirus-faq.md)。

### 5. 构建 Android APK

```bash
bash scripts/build-android.sh
```

> 请预先配置 `ANDROID_HOME`（默认读取 `$HOME/Android/Sdk`）、Java 以及 Rust Android 编译目标。

---

## 测试与验证边界

仓库将公开 CI 自动门禁与本地真号验收严格分开，详见 [分层测试与验证说明](docs/TEST_METHODOLOGY.md)：

| 类别 | 对应入口 | 验证范围 | 是否连接真实贴吧 / 线上 LLM |
| :--- | :--- | :--- | :--- |
| **GitHub CI 自动门禁** | `.github/workflows/ci.yml` | Rust Clippy 与工作区测试（含 `ai_assistant_e2e`、`patrol_and_rules_e2e`、`ai_all_features_e2e`、`multimodal_vision_e2e`）、依赖纯净度校验、前端 lint/类型/单测/构建、Playwright Fixture E2E、Electron 真窗口测试、Docker `/api/health` 冒烟、Windows 交叉编译检查与迁移兼容性测试 | 否（本地 Mock OpenAI 服务与 fixture 数据） |
| **Android 模拟器 CI** | `.github/workflows/android-emulator.yml` | x86_64 KVM 模拟器运行 `TiebaPrimeEmulatorSmokeTest` 调试插桩测试与 R8 Release APK 启动冒烟 | 否（不登录真实贴吧账号，也不覆盖国产 ROM 省电策略） |
| **覆盖率门禁 CI** | `.github/workflows/coverage.yml` | `scripts/ci-coverage.sh` 采集 Web / 桌面端 Node V8 覆盖率与 Rust `cargo-llvm-cov` 覆盖率下限 | 否 |
| **发版前本地只读真号验收** | `tests/real-smoke/mobile-touch-ime.mjs` | 移动端真触控与半屏软键盘（IME）布局验收；强制要求 `TIEBA_PRIME_TEST_GUARD=1` 并复制数据目录，网络层默认拦截写请求 | 仅在维护者本机运行，**绝不在公开 CI 运行** |
| **发版前本地写操作冒烟** | `crates/tieba/tests/smoke_real_tieba.rs` | 仅限专用测试吧与小号验证封禁/解封闭环 | 仅在维护者本机运行，**绝不在公开 CI 运行** |

---

## 项目结构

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
├── assets/              # 品牌图标资源
└── docs/                # 接口契约、引擎/服务说明、测试说明与排查文档
```

---

## 文档

- [接口契约摘要（REST + WebSocket）](docs/API_CONTRACT.md)
- [服务端架构说明](docs/SERVER_SPEC.md)
- [规则与助手引擎说明](docs/ENGINE_SPEC.md)
- [用户检索与足迹分布说明](docs/USER_DOSSIER_SPEC.md)
- [分层测试与验证说明](docs/TEST_METHODOLOGY.md)
- [Windows 安全软件误报与启动排查指南](docs/guides/windows-antivirus-faq.md)
- [贡献指南](CONTRIBUTING.md)
- [安全策略](SECURITY.md)

---

## 安全与免责声明

- **数据存储位置**：贴吧 Prime 不提供中心化账号托管服务，账号会话、配置与数据库保存在你的本地设备或你自行部署的服务器中。默认情况下不向第三方上传账号凭据；若你主动配置了外部模型服务商、远程词库同步地址或外部通知渠道，相关请求内容会按你的配置发送至对应服务。
- **凭据安全**：请勿将 `BDUSS`、`STOKEN`、API Key、`.env` 或签名密钥提交到代码仓库或公开分享。
- **合规使用**：本工具仅供学习交流、个人浏览辅助与合规吧务管理使用。请遵守百度贴吧社区规范及相关法律法规，因使用不当导致的账号风险或法律责任由使用者自行承担。
- **无关联声明**：本项目为独立开源项目，与百度公司及百度贴吧官方无隶属、合作或背书关系。

---

## 开源协议

本项目采用 **[GNU Affero General Public License v3.0 (AGPL-3.0)](./LICENSE)** 协议开源。

你可以自由使用、研究、修改和分发本项目代码，但在分发修改版本或通过网络向他人提供基于本项目的服务时，须同样以 AGPL-3.0 协议公开对应源代码并保留原版权声明。
