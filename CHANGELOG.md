# 更新日志 / Changelog

All notable changes to Tieba Prime will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-31

### Highlights
首个公开发行版本 **Tieba Prime v0.1.0**：基于 Rust（`rustls`）后端与 Svelte 5 前端的跨平台百度贴吧客户端，支持桌面端、Android 与 Docker 自托管，带吧务工具和可导入酒馆角色卡的 AI 助手。

### Added
- **多端发行与 Rust 核心**
  - 核心服务、协议层、规则引擎与数据持久化使用 Rust 实现（`rustls` TLS 栈，无 OpenSSL 依赖；SQLite 通过 `libsqlite3-sys` 捆绑 C 实现）。
  - 提供桌面端、移动端与浏览器轻享版共 21 个发布产物（附 `SHA256SUMS.txt`）：
    - Windows（`x64` / `arm64`）：`Setup.exe`、`Portable.exe`、`.zip`
    - Linux（`x64` / `arm64`）：`.AppImage`、`.deb`
    - macOS（`arm64` / `x64`）：`.dmg`
    - Android（`arm64` / `armv7` / `x86_64`）：`.apk`
    - 浏览器轻享版 `TiebaPrime-<version>-Lite`（`linux-x64` / `linux-arm64` / `win-x64` / `win-arm64` / `macos-arm64` / `macos-x64`，单文件内嵌网页资源，启动后自动打开系统浏览器）。
- **日常看帖与浏览体验**
  - 支持多账号切换（扫码登录、应用内网页登录、Cookie 导入）；Android 端同步 `tieba.baidu.com` `STOKEN` 并提供前台保活服务（支持系统通知、开机自启与电池优化引导）。
  - 支持首页推荐、关注吧/常逛吧管理、热门/正序/倒序看帖、只看楼主、楼中楼展开、发帖与回复、点赞、收藏、浏览历史与私信。
  - 支持搜索框粘贴贴吧链接或分享文案直达，以及 `tiebaprime://` 深链路由（帖子、贴吧、用户页）；Android 端支持从系统贴吧链接直接唤起。
  - 支持跨重启本地列表缓存快照、104 个常用贴吧表情、看图手势缩放、视频手势进度/音量/亮度调节、明暗主题切换与阅读排版调整。
  - 在设置页「记录与关于」集中展示当前版本号与手动更新检查入口。
- **吧务工作台与防误操作护栏**
  - 支持删帖、单人/批量封禁、循环封禁、解封、白名单、封禁/申诉/吧务日志查询，以及多源用户搜索与足迹分布抽屉。
  - 支持规则引擎、混淆文本还原、自动巡检（含演练模式）与待审箱人工复核。
  - 循环封禁遇到应用内解封或检测到目标已在外部被解封时，自动暂停续期并提示确认；目标仍在封禁中时按实际到期时间延后 1 分钟补封。
  - AI 助手发起的所有吧务写操作均须经过人工确认卡逐项确认，不会在无人确认时自动执行。
- **AI 助手与角色卡 / 世界书（RP 工坊）**
  - 内置默认「贴吧助手」与可选角色「牧濑红莉栖 (Amadeus)」（附带 332 条内置世界书，默认不启用）。
  - 兼容常见酒馆角色卡导入（`.png` CCv2/CCv3、`.json`、`.charx` / `.zip`、`.webp`），并提供自有 `tpcard` 整卡 PNG 导入导出（角色、世界书、预设打包为单张图片）。
  - 世界书支持常驻、关键词匹配、可选本地 BM25 模糊召回，以及按轮 `sticky` / `cooldown` / `delay` 计时与 token 预算优先分配。
  - 支持按预设或全局控制思考过程（`<think>` / `<thinking>` / `<thought>`）的显示、折叠或隐藏，流式输出自动拦截未闭合思考标签；支持预设权限收紧与私有世界书隔离。
  - 内置写卡工坊，并在 GitHub Discussions 开放角色卡、世界书与预设交流板块。
- **开源协议与安全边界**
  - 采用 `AGPL-3.0-only` 协议开源；账号凭据本地加密存储；本地免登录模式校验回环 Host 头，云端部署支持管理员口令认证与 `TIEBA_PRIME_ALLOWED_ORIGINS` 跨域白名单。

### Known Issues
- **桌面端未签名**：Windows 与 macOS 构建暂未购买商业代码签名证书，首次启动可能触发 SmartScreen 或 Gatekeeper 提示，参见 `README.md` 与 `docs/guides/windows-antivirus-faq.md`。
- **校验文件未签名**：发布页附带的 `SHA256SUMS.txt` 仅用于核对下载完整性，未经独立数字签名。
