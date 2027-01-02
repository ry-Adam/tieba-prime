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
    <strong>第三方贴吧客户端，桌面 / 浏览器 / Android。<br />无信息流广告，内置吧务工作台与 AI 助手，支持导入 SillyTavern 角色卡。</strong>
  </p>

  <p>
    <a href="https://github.com/ry-Adam/tieba-prime/releases/latest"><strong>下载最新版本</strong></a> ·
    <a href="#界面与功能">界面与功能</a> ·
    <a href="#下载与选包">下载与选包</a> ·
    <a href="#首次运行放行说明">首次运行放行</a> ·
    <a href="#安全">安全</a>
  </p>
</div>

---

## 界面与功能

### 首页

<p align="center"><img src="docs/assets/screenshots/desktop-home.webp" width="640" alt="首页" /></p>

- 信息流不含广告和直播推荐
- 推荐可以按条隐藏
- 搜索框粘贴贴吧链接或分享文案，跳转到对应帖子或贴吧

### 帖子

<p align="center"><img src="docs/assets/screenshots/desktop-thread.webp" width="640" alt="帖子" /></p>

- 楼层按热门 / 正序 / 倒序排列，或只看楼主
- 图片左右滑动、双指缩放；视频手势拖动进度

### 贴吧

<p align="center"><img src="docs/assets/screenshots/desktop-forum.webp" width="640" alt="贴吧页" /></p>

- 吧主和小吧主在贴吧页右侧进入「本吧管理」：待审箱、自动巡检设置、关键词与规则

### 待审箱

<p align="center"><img src="docs/assets/screenshots/desktop-moderation-inbox.webp" width="640" alt="待审箱" /></p>

- 每条待审带判断类别、原因和把握度
- 选好封禁天数后，删帖、删并封、放行或放行并记住
- J / K 键切换上一条、下一条

### 规则与巡检

<p align="center"><img src="docs/assets/screenshots/desktop-moderation-rules.webp" width="640" alt="规则与巡检" /></p>

- 策略包可先演练（`dry_run`）再开巡检处置，支持最近 20 帖试跑
- 一句话让 AI 写策略
- 黑话词库按圈子开关，本吧专属词条单独维护

### 跨吧封禁与循环封禁

- 用户档案里可封禁 1 / 3 / 10 / 30 / 90 天、循环封禁、解封、加本地备注，不要求对方在本吧发过言
- 循环封禁在手动解封或对方在别处被解封时暂停续期并提醒；对方仍在封禁期内，按实际到期时间延后 1 分钟补封
- 删帖、封禁、批量封禁、循环封禁都要过确认卡，只读锁开启后全部禁止

### AI 助手

<p align="center"><img src="docs/assets/screenshots/desktop-assistant-chat.webp" width="640" alt="AI 助手" /></p>

- 提问时附带当前帖子作为上下文，也可以粘贴截图
- 可导入 SillyTavern 角色卡（`.png` / `.json` / `.charx` / `.webp`）、世界书与预设，整卡导出为 PNG 或 JSON
- 113 个结构化工具，兼容 OpenAI、Anthropic、Gemini、Ollama 协议；支持语音输入转写（云端 STT 与系统语音识别）及 RP 上下文预算控制；吧务类工具调用一律弹确认卡
- 帖子、回复、昵称、签名进入模型前加边界标签隔离

角色卡、世界书与预设可分享至 [GitHub Discussions](https://github.com/ry-Adam/tieba-prime/discussions)，发帖前请阅读[置顶说明](https://github.com/ry-Adam/tieba-prime/discussions/1)。附件不要包含 `BDUSS`、`STOKEN`、Cookie、API Key 或本地路径。

### 手机端

<p align="center">
  <img src="docs/assets/screenshots/mobile-home.webp" width="150" alt="移动端首页" />
  &nbsp;
  <img src="docs/assets/screenshots/mobile-forum.webp" width="150" alt="移动端贴吧页" />
  &nbsp;
  <img src="docs/assets/screenshots/mobile-thread.webp" width="150" alt="移动端帖子页" />
</p>

- 底部四栏导航、下拉刷新、半屏软键盘避让、系统返回手势
- Android 版另可选后台保活

---

## 下载与选包

前往 **[GitHub Releases](https://github.com/ry-Adam/tieba-prime/releases/latest)** 下载，页面附带 `SHA256SUMS.txt` 和每个产物的来源证明。

| 设备 | 下载文件 | 备注 |
| :--- | :--- | :--- |
| Windows 10/11 (x64) | `TiebaPrime-<version>-win-x64-Setup.exe` | 安装版（推荐）；也可用 `.zip` 解压到固定目录运行 |
| Windows 10/11 (ARM64) | `TiebaPrime-<version>-win-arm64-Setup.exe` | 另有 `.zip` 解压版 |
| macOS（Apple Silicon / Intel） | `TiebaPrime-<version>-macos-arm64.dmg` / `macos-x64.dmg` | M 系列或 Intel 芯片 |
| Linux（x64 / arm64） | `TiebaPrime-<version>-linux-x64.deb` 或 `.AppImage` | Debian / Ubuntu 使用 `.deb`，其他发行版使用 `.AppImage` |
| Android | `TiebaPrime-<version>-android-arm64.apk` | `arm64-v8a`；旧 32 位设备选 `armv7`，模拟器选 `x86_64` |
| 轻享版（无需 Electron） | `TiebaPrime-<version>-Lite-win-x64.exe` / `-linux-x64.tar.gz` | 单文件本地服务，启动后通过系统浏览器打开；另有 win-arm64、linux-arm64、macos-arm64、macos-x64 |

- `*-Portable.exe` 每次启动都向临时目录解压组件，较易被杀软误报，日常建议使用 `*-Setup.exe` 或 `*-win-*.zip`。
- APK 自 `v0.1.0` 起使用固定签名，覆盖安装即可升级。证书指纹见 [SECURITY.md](./SECURITY.md#android-签名证书指纹)，可用 `apksigner verify --print-certs` 核对。
- Windows 与 macOS 安装包未购买商业签名证书，首次运行会出现系统提示，处理步骤见下方「首次运行放行说明」。
- 下载后可对照 `SHA256SUMS.txt` 校验哈希，并用 `gh attestation verify <文件> --repo ry-Adam/tieba-prime` 确认构建来源，详见 [SECURITY.md](./SECURITY.md#构建与签名验证)。

---

## 首次运行放行说明

### Windows SmartScreen 放行说明

未购买商业 OV/EV 代码签名证书，首次运行安装包或程序时会出现「Windows 已保护你的电脑」提示：

1. 按 [Windows 安全软件误报与启动排查指南](docs/guides/windows-antivirus-faq.md) 使用 `Get-FileHash` 或 `certutil -hashfile` 核对 `SHA256SUMS.txt` 中的哈希，也可用 `gh attestation verify`。
2. 核对一致后点击「**更多信息**」→「**仍要运行**」。
3. 若被火绒、360、腾讯电脑管家或 Microsoft Defender 拦截，按指南从隔离区恢复，并将**安装目录**加入信任区；不要关闭安全软件的整体防护。

### macOS Gatekeeper 放行说明

未购买 Apple Developer ID 签名与公证，首次打开 `.dmg` 或应用时会提示「无法验证开发者」或「已损坏」：

1. 在终端运行 `shasum -a 256 TiebaPrime-<version>-macos-<arch>.dmg`，与发布页的 `SHA256SUMS.txt` 核对。
2. 将应用拖入「应用程序」后，在 Finder 中按住 `Control` 点击（或右键）→ 选择「**打开**」；也可到「系统设置 → 隐私与安全性」中点击「**仍要打开**」。
3. 若仍无法打开且哈希核对无误，执行：
   ```bash
   xattr -dr com.apple.quarantine "/Applications/Tieba Prime.app"
   ```

---

## 安全

- 凭据：`BDUSS` / `STOKEN`、AI API Key 与通知渠道密钥保存在本机 SQLite（或自托管数据库）中，使用 AES-256-GCM 加密；主密钥为用户数据目录下的 `master.key`（Unix 权限 `0600`）。
- 联网：仅访问百度贴吧、配置的 AI 模型接口、通知渠道、更新镜像前缀与 GitHub Releases 检查更新。
- 构建来源：每个发布产物附带 GitHub Actions 生成的来源证明，可用 `gh attestation verify` 校验；Android 发布证书 SHA-256 指纹见 SECURITY.md。
- 版本：发布后的 Tag 不再改动，修复按版本号发布。安全问题请勿公开提交 Issue，按 [SECURITY.md](./SECURITY.md#报告安全漏洞) 中的方式联系。

---

<details>
<summary><strong>从源码构建</strong></summary>

### 环境要求
- **Rust**：1.88+（Edition 2024，Docker 镜像使用 `rust:1.94-bookworm`），不需要 OpenSSL 开发库
- **Node.js**：22+
- **pnpm**：12+（仓库 `packageManager` 锁定 `pnpm@12.14.0`）

### 本地运行（Web + Rust 服务）

```bash
pnpm install

# 终端 1：后端服务（--port 18765 匹配 Vite 的 /api 代理）
cargo run -p tieba-prime -- --port 18765

# 终端 2：前端开发服务器
pnpm dev:web
```

构建前端静态产物：`pnpm build:web`（输出 `apps/web/dist`）。测试与门禁：

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm check:web
pnpm lint
bash scripts/quality-gate.sh
```

### 单文件轻享版（Lite）

```bash
# Linux x64 压缩包（默认）
bash scripts/build-lite.sh --linux

# 交叉构建 Windows x64 单文件（需要 x86_64-pc-windows-gnu 和 mingw-w64）
bash scripts/build-lite.sh --windows
```

### 桌面端（Electron）

```bash
pnpm build:desktop:linux   # Linux（AppImage / DEB）
pnpm build:desktop:win     # Windows x64
pnpm build:desktop:mac     # macOS（发布工作流构建 arm64 与 x64 .dmg）
```

### Android APK

```bash
bash scripts/build-android.sh
```

需配置 `ANDROID_HOME`（默认读取 `$HOME/Android/Sdk`）、Java 与 Rust 的 Android 编译目标。发布签名密钥仅保存在维护者本机与 GitHub Actions Secrets；`--allow-dev-signing` 签发的临时证书 APK 请勿分发。

</details>

<details>
<summary><strong>Docker 自托管部署</strong></summary>

```bash
cp deploy/.env.example deploy/.env
# 编辑 deploy/.env，设置 TIEBA_PRIME_MASTER_KEY 与 TIEBA_PRIME_ADMIN_PASSWORD
# 需要从自定义域名跨域访问时，再配置 TIEBA_PRIME_ALLOWED_ORIGINS

docker compose -f deploy/docker-compose.yml up -d --build
```

端口由 `deploy/.env` 中的 `TIEBA_PRIME_PORT` 控制，默认 `18765`；启用 PostgreSQL 可在 compose 中加 `--profile postgres`。

环境变量（完整模板见 `deploy/.env.example`）：

| 变量 | 说明 |
| :--- | :--- |
| `TIEBA_PRIME_BIND_ADDR` | 监听地址，默认 `127.0.0.1`；公网部署建议放在 HTTPS 反向代理后面 |
| `TIEBA_PRIME_PORT` | 服务端口，默认 `18765` |
| `TIEBA_PRIME_DATABASE_URL` | 数据库地址；默认 `sqlite:///data/tieba_prime.db?mode=rwc`，也可以填 PostgreSQL 连接串 |
| `TIEBA_PRIME_MASTER_KEY` | **必填**，凭据加密主密钥，至少 12 位且不能使用模板默认值，建议 32 位以上随机字符串 |
| `TIEBA_PRIME_ADMIN_PASSWORD` | **必填**，云端登录密码 |
| `TIEBA_PRIME_ALLOWED_ORIGINS` | 允许的浏览器跨域来源，逗号分隔 |
| `TIEBA_PRIME_TRUST_PROXY` | 只在受控反向代理后面才设为 `1`，否则登录限流不信任转发头 |
| `TIEBA_PRIME_FIXTURE_MODE` | 离线演示回放模式，正式部署保持 `false` |
| `RUST_LOG` | 日志级别，默认 `info` |

</details>

<details>
<summary><strong>架构与测试</strong></summary>

### 架构

- Rust 核心使用 `rustls`（不依赖 `openssl` / `openssl-sys` / `native-tls`，SQLite 使用 `libsqlite3-sys`），Web、Electron 桌面端、轻享版、Android（Tauri 内嵌核心，监听 `127.0.0.1:0`）与 Docker 共用。
- 共享模型定义于 `crates/domain`，通过 `ts-rs` 导出至 `apps/web/src/lib/types/generated/`。
- Electron 桌面端使用独立 Cookie `partition` 隔离多个内嵌浏览器账号，用于网页登录与人机验证；因包含 Chromium 运行时，安装包约 83–123 MB。
- Android 可开启后台保活：静音常驻通知、息屏暂停刷新、`JobScheduler` 与心跳闹钟拉活、开机恢复、下拉快捷磁贴及国产 ROM 省电设置跳转。
- 接口基于百度贴吧现有网页与客户端接口；巡检与 AI 总结结果需人工复核。

### 测试

详见 [分层测试与验证说明](docs/TEST_METHODOLOGY.md)：

| 类别 | 入口 | 验证范围 | 连接真实贴吧 / 线上 LLM |
| :--- | :--- | :--- | :--- |
| GitHub CI | `.github/workflows/ci.yml` | Rust Clippy 和工作区测试、依赖纯净度、前端 lint / 类型 / 单测 / 构建、Playwright Fixture E2E、Electron 真窗口、Docker 健康检查、Windows 交叉编译、迁移兼容性 | 否（本地 Mock OpenAI 与 fixture 数据） |
| Android 模拟器 CI | `.github/workflows/android-emulator.yml` | x86_64 KVM 模拟器运行调试插桩测试与 R8 Release 启动冒烟 | 否 |
| 覆盖率 | `.github/workflows/coverage.yml` | Web / 桌面端 Node 覆盖率与 Rust `cargo-llvm-cov` 强制下限（35% 行 / 30% 函数初始防退化阈值） | 否 |
| 本地只读真号验收 | `tests/real-smoke/mobile-touch-ime.mjs` | 移动端触控与半屏软键盘布局；需设 `TIEBA_PRIME_TEST_GUARD=1`，默认拦截写请求 | 仅维护者本机，不运行于公开 CI |
| 本地写操作冒烟 | `crates/tieba/tests/smoke_real_tieba.rs` | 用专用测试吧与小号测试封禁 / 解封 | 仅维护者本机，不运行于公开 CI |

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
- [威胁模型与生产可靠性手册（信任边界、攻击面缓解、失败模式与局限）](docs/THREAT_MODEL_AND_RELIABILITY.md)
- [工程方法论与 AI 辅助高密度交付实践（分层契约、缺陷复盘与多端溯源）](docs/ENGINEERING_WORKFLOW.md)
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

- **数据存储位置**：贴吧 Prime 不提供中心化账号托管服务，账号会话、配置与数据库保存在本地设备或自部署服务器中。默认不向第三方上传账号凭据；若主动配置了外部模型服务商、通知渠道、远程词库同步地址或更新镜像前缀，相关请求按配置发往对应服务。
- **凭据安全**：请勿将 `BDUSS`、`STOKEN`、API Key、`.env` 或签名密钥提交到代码仓库或公开分享。
- **合规使用**：本工具仅供学习交流使用，请于下载后 24 小时内删除。请遵守百度贴吧社区规范及相关法律法规，因使用不当导致的账号风险或法律责任由使用者自行承担。
- **无关联声明**：本项目为独立开源项目，与百度公司及百度贴吧官方无隶属、合作或背书关系。

---

## 开源协议

**[GNU Affero General Public License v3.0 (AGPL-3.0)](./LICENSE)**

可自由使用、修改、分发本项目代码。分发修改版本或通过网络向他人提供基于本项目的服务时，需同样以 AGPL-3.0 公开对应源代码并保留原版权声明。
