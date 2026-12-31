# 贴吧 Prime 分层测试与验证说明

本文档说明仓库现有的五级验证分层、脚本入口以及各层级的覆盖范围与已知局限。

## 一、五级验证分层

| 层级 | 触发时机 | 覆盖内容 | 执行命令 |
| :--- | :--- | :--- | :--- |
| **T0 静态与单测** | 日常改动 | Rust 单元测试、`ts-rs` 类型导出、锁文件禁用原生依赖检查、文案规范扫描、前端与 E2E 类型检查 | `bash scripts/fast-verify.sh t0` |
| **T1 服务端与离线评测** | 后端 / 规则改动 | SQLite 进程内 Axum 集成测试（`api_integration`）+ **156 条**离线黄金规则评测（`eval_golden`） | `bash scripts/fast-verify.sh t1` |
| **T2 Web E2E 与截图** | 前端 / 联调改动 | 启动 `--fixture-mode` 的 `tieba-prime`（使用 `/dev/shm` 临时 SQLite 库），以 Playwright 并发运行 E2E 用例、DOM 检查与截图 | `bash scripts/fast-verify.sh t2` |
| **T3 Electron 真窗口** | 桌面壳改动 / 发布前 | Playwright Electron 测试（`tests/e2e/specs/electron.spec.ts`）验证桌面窗口启动与 `ViewportCoordinator` 布局 | `bash scripts/fast-verify.sh t3` |
| **T4 真实账号冒烟** | 协议联调 / 发版前 | 需显式设置 `TIEBA_PRIME_TEST_BDUSS` 与 `TIEBA_PRIME_TEST_ALLOWED_FIDS`（可选 `TIEBA_PRIME_TEST_ALLOWED_TARGETS`），运行 `smoke_real_tieba` 忽略用例 | `bash scripts/fast-verify.sh t4` |

> 耗时取决于机器性能与 Cargo / Playwright 缓存状态；文档不再承诺固定秒数。

## 二、E2E 辅助工具与测试集

实际路径位于 `tests/e2e/helpers/` 与 `tests/e2e/specs/`（当前共 23 个 `.spec.ts` 文件）：

1. **页面入口与出口检查 (`tests/e2e/specs/route_graph.spec.ts`)**
   - 遍历主要导航页、抽屉（用户档案、帖子详情、AI 助手）与弹窗。
   - 检查抽屉/弹窗具备有效关闭方式（点击关闭按钮或按 `Escape`），避免出现无法退出的状态。
2. **DOM 健康检查 (`tests/e2e/helpers/dom-health.ts`)**
   - 自动检查：
     - 未出现未预期的 `console.error`、`pageerror` 或 4xx/5xx API 错误；
     - 无明显横向滚动条溢出（`scrollWidth <= clientWidth + 2`）；
     - 图片加载与异常文本（`undefined`、`NaN`、`[object Object]`）检查；
     - 运行时 DOM 文本禁用术语检查（补充源码 grep，覆盖动态拼接内容）；
     - 可见按钮与输入框基础尺寸及遮挡检查（`document.elementsFromPoint`）。
3. **键盘、鼠标与防重入检查 (`tests/e2e/specs/native_interactions.spec.ts`)**
   - 通过 Playwright `page.keyboard` / `page.mouse` 验证快捷键、列表选择、`Escape` 退出、拖拽排序与分割栏调整，以及连续点击确认按钮的防重入处理。
4. **业务流程用例 (`tests/e2e/specs/workflows.spec.ts` 等)**
   - 覆盖贴吧浏览流、广告过滤、楼中楼展开、多源用户搜索、档案抽屉「足迹与分布」与定向检测（fixture 用户 `tb.1.luna`）、跨吧封禁/循封/解封回滚、批量封禁解析与 WebSocket 进度、规则编辑与试跑、AI 助手权限与确认卡以及通知渠道配置测试。
5. **AI 助手、巡检与视觉门禁专题用例**
   - `tests/e2e/specs/ai-assistant.spec.ts`：覆盖 AI 助手对话、工具调用与人工确认卡流程（CI 的 `e2e` 与 `ai-agent-and-patrol-regression` 均运行）。
   - `tests/e2e/specs/patrol-and-rules.spec.ts`：覆盖巡检规则配置、演练回放与审核收件箱流程（CI 的 `e2e` 与 `ai-agent-and-patrol-regression` 均运行）。
   - `tests/e2e/specs/visual-gate.spec.ts`：采集关键页面视觉门禁截图并配合健康断言（随 `desktop-light` 项目在 CI 的 `e2e` 中运行）。
6. **截图矩阵与接触表 (`tests/e2e/specs/visual_matrix.spec.ts` + `tests/e2e/helpers/contact-sheet.mjs`)**
   - 采集多档视口与明暗主题截图并生成接触表拼图，便于人工或辅助工具集中核查界面状态。
7. **本地复用配置**
   - `scripts/fast-verify.sh t2` 使用已编译的 `target/debug/tieba-prime` 与 `/dev/shm` 下的临时 SQLite 库，减少磁盘 I/O 与重复启动开销。

## 三、扩展自动化测试层（CI vs 仅限本地）

| 测试资产 | 运行位置 | 覆盖内容 | 外部网络 |
| :--- | :--- | :--- | :--- |
| `crates/server/tests/ai_assistant_e2e.rs` | GitHub CI（`rust` 及 `ai-agent-and-patrol-regression`） | 真实 HTTP Router + 本地 `TcpListener` Mock OpenAI Server + `RecordingTiebaGateway` 验证多轮工具编排、确认卡与凭据不泄露 | 零外部请求 |
| `crates/server/tests/patrol_and_rules_e2e.rs` | GitHub CI（`rust` 及 `ai-agent-and-patrol-regression`） | 规则引擎、防混淆清洗、词库、巡检流水线、双模型路由/故障转移、批量与循环封禁防误封护栏、数据留存清理 | 零外部请求 |
| `crates/server/tests/ai_all_features_e2e.rs` | GitHub CI（`rust`：`cargo test --workspace`） | 模型提供方 CRUD 与密钥脱敏、会话生命周期、长期记忆、107 工具目录不变量、私信与吧务确认卡、权限三态与循环封禁工具 | 零外部请求 |
| `crates/server/tests/multimodal_vision_e2e.rs` | GitHub CI（`rust`：`cargo test --workspace`） | 本地 Mock 图片服务（含异常 MIME、损坏 PNG、超限、SSRF 重定向）与多模态视觉链路测试 | 零外部请求 |
| `tests/e2e/specs/ai-assistant.spec.ts`、`patrol-and-rules.spec.ts`、`visual-gate.spec.ts` | GitHub CI（`e2e`；前两者同时在 `ai-agent-and-patrol-regression` 中运行） | AI 助手前端流程、巡检与规则界面、关键页面视觉门禁 | 本地 fixture 模式 |
| `TiebaPrimeEmulatorSmokeTest.kt` + `.github/workflows/android-emulator.yml` | GitHub CI（`push main` 相关路径改动 / `workflow_dispatch`） | x86_64 KVM Android 模拟器上的调试构建插桩测试与 R8 Release APK 启动冒烟 | 无真实贴吧账号 |
| `scripts/ci-coverage.sh` + `.github/workflows/coverage.yml` | GitHub CI（`push`/`pull_request` `main` / `workflow_dispatch`） | Web 与桌面端 Node V8 覆盖率，以及 Rust `cargo-llvm-cov` 覆盖率下限检查 | 零外部请求 |
| `tests/real-smoke/mobile-touch-ime.mjs` | **仅限本地发版前**（不在公开 CI 运行） | 移动端真触控与半屏软键盘（IME）只读验收；强制启用 `TIEBA_PRIME_TEST_GUARD=1`、复制 `--data-dir` 至临时目录并在 Playwright 网络层默认拒绝写请求 | 读取真实本地数据副本，拦截写请求 |
| `crates/tieba/tests/smoke_real_tieba.rs`（T4） | **仅限本地发版前**（不在公开 CI 运行） | 仅限专用测试吧与小号，验证真实封禁/解封闭环 | 连接真实百度贴吧 |

## 四、已知差异与限制

- **脚本与 Playwright 项目名差异**：`tests/e2e/playwright.config.ts` 当前定义的项目名为 `desktop-light`、`desktop-dark`、`compact-1024`、`mobile-light`、`mobile-dark` 与 `electron`；`scripts/fast-verify.sh` 的 `t2` 分支目前仍传入旧项目名 `--project=desktop-1440 --project=mobile-390`，运行前请留意或直接通过 Playwright CLI 指定现行项目名。
- **离线评测边界**：T1 的 156 条黄金评测、上述 `crates/server/tests/*_e2e.rs` 与 T2 的 `--fixture-mode` 均不连接真实百度贴吧或线上 LLM 服务商，只能验证确定性逻辑、安全护栏与交互流程，无法替代真实协议联调（T4）与真实设备验收。
- **Android 模拟器边界**：`android-emulator.yml` 运行在 x86_64 KVM 模拟器，不覆盖 ARM64 真机与国产 ROM 后台清理/省电策略；`TiebaPrimeEmulatorSmokeTest.kt` 位于 gitignored 的 `apps/mobile/src-tauri/gen/android/` 目录中。
- **多模态视觉后端边界**：`multimodal_vision_e2e.rs` 的测试范围与已知边界详见该文件头注释。
- **覆盖率下限阶段**：`coverage.yml` 中 Rust 层的初始烟雾阈值仍待首次 CI 基线数据跑出后再校准收紧。
