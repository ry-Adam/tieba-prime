# 工程方法论与 AI 辅助高密度交付实践

本文面向资深工程师与技术评审，说明 **贴吧 Prime** 如何在大量 AI 辅助开发与多端并行交付下维持工程可控性。核心原则很简单：**不依赖提示词里的「请小心」，而依赖编译器边界、契约门禁、真实 Wire 级端到端测试与不可变发布溯源。**

本文所有路径、脚本、工作流与缺陷复盘均对应仓库当前真实代码，可直接核验；涉及尚未收口的遗留项会显式标注现状，不做夸大。

---

## 一、架构先行的多 crate 分层边界

仓库通过 Cargo workspace 将职责拆为单向依赖的四层 Rust crate 与三个应用端（依存关系可在各 `Cargo.toml` 直接核对）：

```mermaid
flowchart LR
    domain["crates/domain\n共享 DTO / 枚举 / 权限域\n(ts-rs 导出源)"]
    tieba["crates/tieba\n贴吧协议客户端 / 缓存\n(pure-Rust rustls)"]
    engine["crates/engine\n规则 / 清洗 / 护栏 / LLM / 助手\n(可完全离线运行)"]
    server["crates/server\nAxum HTTP+WS / SQLx 双库\n(desktop / mobile_local / cloud)"]
    web["apps/web\nSvelte 5 + TypeScript\n(generated/*.ts)"]
    desktop["apps/desktop\nElectron 外壳"]
    mobile["apps/mobile\nTauri 2 Android\n(android-plugin 单一真相源)"]
    lite["embed-web\nLite 单文件 / Docker"]

    domain --> tieba
    domain --> engine
    domain --> server
    tieba --> server
    engine --> server
    domain --> mobile
    domain -. "ts-rs 绑定" .-> web
    web --> desktop
    web --> mobile
    web --> lite
    server --> desktop
    server --> mobile
    server --> lite
```

### 为什么这种分层显著降低 AI 修改的上下文污染

1. **缩小单次变更的读取与回归半径**：改协议解析只需读取 `crates/tieba`，不必把 Axum 路由、SQLx 迁移或 LLM 编排塞进上下文；改规则清洗、SSRF 校验或确认卡状态机只需在 `crates/engine` 里跑离线单测与黄金评测（`crates/engine/tests/eval_golden.rs`），无需拉起数据库或浏览器。
2. **用类型系统代替口头约定**：所有跨端数据结构只定义在 `crates/domain`。一旦 AI 或人工改了字段名、枚举变体或可选性，Rust 编译器与 `ts-rs` 导出检查、`svelte-check` 会同时报错，避免“改了一半漏了另一半”。
3. **纯 Rust TLS 与零禁用原生依赖**：`scripts/quality-gate.sh` 扫描 `Cargo.lock` 与 `apps/mobile/src-tauri/Cargo.lock`，硬性禁止 `openssl`、`openssl-sys`、`native-tls`、`libwebp-sys`、`opencv`、`zbar-sys`，确保 Linux / Windows 交叉编译、Docker 与 Android NDK 构建不因系统 C 库漂移而失控。

---

## 二、契约锁死机制：从源头消灭前后端字段漂移

单一真相源（SSOT）校验收口在 `scripts/ci-check-api-compat.sh`，同时被 `scripts/quality-gate.sh` 与 `.github/workflows/ci.yml` 调用，包含四道硬断言：

| 步骤 | 校验内容 | 对应入口 |
| :--- | :--- | :--- |
| 1/4 双向路由契约 | 扫描 `apps/web/src/lib/api/*.ts` 与 `crates/server/src/routes/mod.rs`（当前注册 200 条 `/api/*` 路径、251 个方法路由），防止前端调用不存在的接口或后端遗留未声明接口 | `scripts/ci-check-api-compat.sh` |
| 2/4 规格文档一致性 | 检查接口契约与规格文档是否随路由/结构变更保持对齐 | `scripts/ci-check-api-compat.sh` |
| 3/4 `ts-rs` 零漂移校验 | 在临时目录重新运行 `crates/domain` 的 `ts-rs` 导出，与已提交的 `apps/web/src/lib/types/generated/*.ts`（当前 270 个 DTO 绑定文件 + `index.ts`）逐文件比对；新增、删除或内容不一致均直接失败 | `scripts/ci-check-api-compat.sh` |
| 4/4 能力注册表全覆盖 | 运行 `cargo test -p tieba-prime --lib capability_registry`（`every_api_route_in_router_is_classified_without_drift`），强制 100% 的 `/api/*` 路由都有明确能力分类，不许出现“新加接口忘了归类” | `crates/server/src/capability_registry/tests.rs` |

除此之外，`scripts/ci-check-db-migrations.sh` 校验 `crates/server/migrations/sqlite/0001_init.sql` 与 `crates/server/migrations/postgres/0001_init.sql` 双库结构一致性，`scripts/ci-check-release-meta.sh` 校验版本号对齐、文档链接与敏感信息模式。

---

## 三、多 Agent 并行拆解与文件所有权隔离

在多个任务并发推进时，最容易出现的事故不是单个 Agent 写错逻辑，而是**两个任务并发覆盖共享文件、生成物漂移或互相掩盖测试失败**。本仓库采用三条实操约束：

1. **按目录边界切片并写死文件所有权**：
   - 每个并行任务在派发时必须显式声明「可修改文件白名单」与「严禁触碰目录」。例如：协议缓存改动锁定在 `crates/tieba/`，原生保活与权限改动锁定在 `apps/mobile/android-plugin/`，CI 覆盖率与工程文档改动锁定在 `.github/workflows/coverage.yml`、`scripts/ci-coverage.sh` 与 `docs/`。
2. **共享汇合文件单一写者**：
   - `crates/server/src/routes/mod.rs`、`crates/server/src/capability_registry/mod.rs`、`apps/web/src/lib/types/generated/*.ts` 等高冲突文件只允许由收口任务修改并统一重跑 `ts-rs` 导出与 `scripts/ci-check-api-compat.sh`，禁止多任务并发争抢。
3. **交叉验收而非自证清白**：
   - 单个任务完成局部修改后，收口阶段必须核对 `git status`、确认无越界修改，并按改动面执行 `scripts/ci-check-api-compat.sh`、`scripts/ci-check-db-migrations.sh`、`cargo test --workspace` 与对应的 Playwright / 真机验证。
   - **禁止把「语法检查通过」当作「功能验收通过」**：静态扫描、离线单测与端到端 Wire 测试各管一层，缺一不可。

---

## 四、真实复盘：为什么「700+ Rust 测试全绿」依然会有生产漏网

当前仓库 `crates/` 下有 **750** 项 `#[test]` / `#[tokio::test]`（另加 `apps/mobile/src-tauri/src` 下 12 项，合计 **762** 项；`cargo test --workspace` 含文档测试共 **1,016** 条通过）、**15** 个离线集成测试套件（外加 1 个仅限本机测试吧运行的 `smoke_real_tieba.rs`）、**28** 个 Web 单元/回归测试文件（**194** 条用例）、**14** 个 Electron 桌面端测试文件与 **24** 个 Playwright E2E `.spec.ts`。

即便如此，仅靠底层单测与 Mock 仍多次漏过真实缺陷。以下是 4 个可在本仓库代码中直接核验的典型案例：

### 1. Mock 测试漏过 `RoleRoutedLlmAdapter` 的采样参数透传问题
- **现象与盲区**：早期单测要么直接 mock 底层 `LlmClient` trait，要么绕过路由层直调协议适配器，看不见角色路由切换时调用方覆盖的预设采样参数（如 `temperature`、`top_p`）与动态调整的 `max_tokens` 是否真正落到了出站 HTTP 请求体里。
- **落地防线**：
  - 在 `crates/engine/src/llm/routing.rs` 中显式收口 `with_caller_overrides`：当通过路由切换到目标/备选服务商时，保留调用方的 `sampling_overrides` 与显式修改过的 `max_tokens`，同时强制以路由结果为准锁定 `base_url`、模型名与 API Key。
  - 在 `crates/server/tests/ai_assistant_e2e.rs`、`ai_all_features_e2e.rs`、`patrol_and_rules_e2e.rs` 中改用真实 Axum Router + 本地 `tokio::net::TcpListener` HTTP/1.1 Mock OpenAI Server，抓包记录每一笔原始请求头与请求体做断言（覆盖多轮工具调用、主备容灾切换与凭据零泄露）。

### 2. 本地时区与跨日边界导致签到缓存污染
- **现象与盲区**：贴吧签到严格按**北京时间（UTC+8）00:00** 跨日重置。如果前端用设备本地日期（或忽略日期键）缓存昨日关注吧快照，海外时区设备或跨零点前后的用户会看到「今日未签却显示昨日已签」。
- **落地防线**：
  - 前端新增 `apps/web/src/lib/utils/beijing-date.ts`（显式 UTC+8 偏移 `getBeijingDateKey` 与 `sanitizeSignForumsForDate`），跨日后仅保留吧名/头像/等级用于瞬开，将 `is_sign_in`、`svip_is_sign`、`today_exp` 强制归零。
  - 后端签到列表缓存按 `sign_forum_list:{auth}:{cst_day}` 分键（`crates/tieba/src/cache/gateway_reads.rs`），一键签到与强制刷新前先调 `invalidate_sign_list()`（`crates/server/src/routes/ops/sign.rs`）。
  - 回归用例 `apps/web/src/tests/sign-cross-day-cache.test.mjs` 直接断言 `2027-01-01T15:59:59Z` -> `16:00:00Z` 零点切换与海外时区场景。

### 3. Android `adjustResize` 下软键盘收缩视口导致聊天列表未抬升
- **现象与盲区**：桌面浏览器没有软键盘动画，常规 fixture E2E 很难复现移动端 WebView 的真实视口抖动。`apps/mobile/android-plugin/AndroidManifest.snippet.xml` 设置 `android:windowSoftInputMode="adjustResize"` 后，键盘弹出收缩可视区高度，仅靠静态样式或单次滚动无法保证最新消息持续贴底可见。
- **落地防线**：
  - 在 `apps/web/src/lib/components/assistant/AssistantDrawer.svelte` 组合 `ResizeObserver` + `visualViewport` `resize` 监听 + `ui.imeInset` 响应式依赖 + 聚焦钉底窗口（`focusPinUntil = Date.now() + 650` 及 `[140, 320]` ms 补偿滚动）。
  - 通过 `apps/web/src/tests/assistant-preset-context-and-keyboard.test.mjs` 锁死关键行为契约，并在发版前配合 `tests/real-smoke/mobile-touch-ime.mjs` 做只读真触控与半屏 IME 布局验收。

### 4. 纸面门禁排查与收口（已全部落实为硬门禁）
只跑不卡的 CI 检查比没有检查更危险，因为它会制造虚假安全感：

- **已收口 — Rust 覆盖率门禁**：此前 `.github/workflows/coverage.yml` 对 `rust-coverage` 设置了 `continue-on-error: true`、`RUST_MIN_LINES: "1.0"`、`RUST_MIN_FUNCS: "1.0"`，并在 `coverage-summary` 里将其放入 `informational` 豁免集合——实质只是“跑个日志看一眼”。本次已移除 `continue-on-error: true` 与 `informational` 豁免，启用 `--enforce-thresholds`，并在 `coverage.yml` 与 `scripts/ci-coverage.sh` 统一将初始非退化门槛设为 `RUST_MIN_LINES: "35.0"`、`RUST_MIN_FUNCS: "30.0"`（待首次 `cargo-llvm-cov` CI 实测产物后校准上调至 `baseline - 3%`）。
- **已收口 — ESLint 零警告硬门禁与 Cargo Manifest 零警告**：已修正 `apps/web/eslint.config.js` 的规则块覆写顺序并彻底清零全部 1,004 条前端 ESLint 警告（1,004 → 0），`apps/web/package.json` 的 `lint` 脚本已收紧为 `oxlint -D correctness src && eslint src --max-warnings=0`（并由 `scripts/quality-gate.sh` 自动继承阻断）；同时清理了 4 个 `crates/*/Cargo.toml` 的 `cargo::redundant_homepage` 警告。
- **真实 Wire 抓包立功实证**：新增 `crates/server/tests/wire_production_e2e.rs` 首跑即抓出「默认 `ThinkingEffort::Auto` 会将普通非推理模型（如 `gpt-4o-mini`）的显式预设 `max_tokens` 静默抬升至 `8192`」的隐蔽问题，随即在 `crates/engine/src/assistant/rp_turn.rs` 与 `prompt.rs` 改为按模型目录画像 `supports_reasoning` 判定，既保住推理模型又不篡改普通模型的显式 `max_tokens`。

---

## 五、多端不可变发布与溯源闭环

正式发布由 `.github/workflows/release.yml` 编排（触发 `v*` tag 时强制执行 `check-release-meta` 并复用 `.github/workflows/ci.yml`，不允许 `skip_ci` 或 `allow_dev_signing` 绕过），覆盖五类形态、21 个 Release 文件产物及 Docker 镜像：

| 形态 | 构建脚本 / 入口 | 关键防漂移与校验机制 |
| :--- | :--- | :--- |
| 单文件轻享版（Lite） | `scripts/build-lite.sh` | 启用 `--features embed-web`，将 `apps/web/dist` 通过 `rust-embed` 打入单个二进制，默认端口 `18765` |
| 桌面端（Electron） | `pnpm build:desktop:{linux,win,mac}` | `release.yml` 覆盖 Linux/Windows x64+ARM64 与 macOS arm64+x64，打包后执行无 dev server 存活冒烟 |
| Android（Tauri 2） | `scripts/build-android.sh` | 以 `apps/mobile/android-plugin/` 为单一真相源（Kotlin 插件、保活服务、`AndroidManifest.snippet.xml`、`proguard-rules.pro`、`TiebaPrimeEmulatorSmokeTest.kt`），通过幂等合并同步至 gitignored 的 `apps/mobile/src-tauri/gen/android/`；构建前校验 `PINNED_TAURI_CLI` 与 `Cargo.lock` 中 `tauri` 版本一致；签发后强制 `apksigner verify --verbose` |
| Docker 自托管 | `deploy/Dockerfile`、`deploy/docker-compose.yml` | 启用 Buildx `sbom: true` 与 `provenance: mode=max` |
| 溯源与校验和 | `.github/workflows/release.yml` | 汇总 `SHA256SUMS.txt` 并调用 `actions/attest-build-provenance@v4` 为 Release 附件生成 SLSA Build Provenance |

> **诚实说明**：`SHA256SUMS.txt` 本身未经独立 PGP/Sigstore 数字签名，仅用于排查下载损坏或与发布页比对，防替换需配合 `gh attestation verify` 验证来源证明。Windows 与 macOS 桌面包目前未购买商业代码签名证书。

---

## 六、相关文档

- [安全威胁模型与生产可靠性手册](./THREAT_MODEL_AND_RELIABILITY.md)
- [分层测试与验证说明](./TEST_METHODOLOGY.md)
- [安全策略与信任说明](../SECURITY.md)
- [服务端规格（`crates/server`）](./SERVER_SPEC.md)
- [引擎规格（`crates/engine`）](./ENGINE_SPEC.md)
- [接口契约](./API_CONTRACT.md)
