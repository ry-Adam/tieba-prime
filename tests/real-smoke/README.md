# 真号本地验收测试 (`tests/real-smoke`)

> **仅限本地发版前人工验收，绝不在公开 GitHub CI 中运行。**

本目录包含两类本地真号测试：

1. **移动端真触控 + 半屏软键盘（IME）只读验收**（[mobile-touch-ime.mjs](./mobile-touch-ime.mjs)）——基于 Round 2 (W8) 真实账号移动端 QA 沉淀的可复用只读回归脚本。
2. **Rust 贴吧写操作冒烟测试**（`smoke_real_tieba`）——仅限专用测试吧与小号，验证封禁/解封闭环。

---

## 1. 移动端真触控 + 半屏 IME 只读验收 (`mobile-touch-ime.mjs`)

### 安全保证（不可绕过）

- **数据目录零污染**：启动前把 `--data-dir` 整目录以二进制方式复制到 `os.tmpdir()` 下的 `0700` 临时目录（跳过 `*.lock` 文件），退出时自动删除（除非显式传 `--keep-tmp`）。绝不修改用户原始数据库。
- **凭据零读取/零打印**：脚本不会读取、解析或输出 `master.key`、`BDUSS`、`STOKEN`、`Cookie` 内容；错误日志中也会剥离 URL 查询参数。
- **强制启用服务端安全围栏**：始终以 `TIEBA_PRIME_TEST_GUARD=1` 和 `TIEBA_PRIME_TEST_MODE=1` 启动 `tieba-prime`（同时清除父进程中的 `TIEBA_PRIME_TEST_ALLOWED_*` / `TIEBA_PRIME_TEST_BDUSS` / `TIEBA_PRIME_TEST_STOKEN`）；若调用方显式将 `TIEBA_PRIME_TEST_GUARD` 设为非 `1`，脚本直接拒绝运行；启动后强制校验 `/api/health` 返回 `data.test_guard_active === true`。
- **Playwright 网络层第二道防线（默认全拒）**：拦截所有非 `GET`/`HEAD`/`OPTIONS` 请求；除极小的只读/临时会话白名单（`POST /api/auth/ws-ticket`、`POST /api/accounts/qr/start`）外，其余 `/api/*` 写请求及任何发往百度域名的写请求均直接 `route.abort('blockedbyclient')`，确保误触也绝不会写入真实贴吧。
- **完整清理**：通过 `SIGINT` / `SIGTERM` / `finally` 确保关闭浏览器、静态资源服务、后端进程并删除临时数据副本，释放端口。

### 覆盖范围（`hasTouch: true, isMobile: true, deviceScaleFactor: 2`）

视口矩阵：`360×800`、`390×844`、`360×390`（Android `adjustResize` 半屏键盘）、`360×340`（紧凑键盘）、`800×360`（横屏）、以及模拟 `window.visualViewport` 单独缩小的 iOS / WKWebView IME（布局 `360×800`、`visualViewport.height = 390`）。

| Suite ID | 覆盖页面与核心检查 |
| --- | --- |
| `home` | 首页、逛吧、吧内帖子流窄屏溢出与过滤框 `360×390` IME |
| `thread` | 发帖弹窗、帖子详情、`FloorCommentsSheet`（检查 `360×390`/`360×340`/`800×360` 楼中楼可见高度）、`ReplyComposerSheet`（IME、展开表情防重复行、触控横屏禁显 `⌘/Ctrl+Enter`） |
| `search` | 全局搜索 `360×390` IME、iOS `visualViewport` 底栏隐藏、结果页与横屏 |
| `profile` | `ProfileDrawer` 自己/他人页签、`备注`/`管理` 输入 IME、`800×360` 横屏内容区可见高度 |
| `modhub` | 吧务中心、待审箱、`BatchBanPane` / 循封弹窗、`DailyPatrolPanel`、`TeachKnowledgeModal`（正确忽略折叠 `<details>` 内隐藏元素，零误报）、`RulesAdvancedView` |
| `assistant` | `AssistantDrawer`、`AssistantMemoryPanel`（输入框抗挤压宽度 + IME）、`AssistantComposer`（半屏/紧凑/iOS VV/横屏） |
| `messages` | 消息页、私信列表、私信会话输入 IME、iOS VV、竖横屏旋转保留会话检查 |
| `settings` | 设置各子页（含 `ModelsSection`、逛吧过滤规则等 IME）、`LoginDialog`（扫码横屏裁切 + 粘贴凭据 IME） |

### 常用命令

```bash
# 使用自动探测路径运行全部套件
node tests/real-smoke/mobile-touch-ime.mjs --out-dir /tmp/tp-real-smoke

# 显式指定二进制、数据目录和输出目录
node tests/real-smoke/mobile-touch-ime.mjs \
  --bin target/debug/tieba-prime \
  --web-dist apps/web/dist \
  --data-dir /path/to/tieba-prime-data \
  --out-dir /tmp/tp-real-smoke

# 只跑指定套件，并开启 <28px 触控热区失败判定
node tests/real-smoke/mobile-touch-ime.mjs \
  --only thread,profile,messages \
  --shots all \
  --check-touch-targets \
  --out-dir /tmp/tp-real-smoke
```

### CLI 参数

| 参数 | 环境变量 | 说明 |
| --- | --- | --- |
| `--bin <path>` | `TIEBA_PRIME_SERVER_BIN` | `tieba-prime` 可执行文件；默认依次探测 `target/release/tieba-prime`、`target/debug/tieba-prime`、`/tmp/tp-cargo-w6/debug/tieba-prime` |
| `--web-dist <path>` | — | 前端构建产物目录，默认 `apps/web/dist` |
| `--data-dir <path>` | `TIEBA_PRIME_DATA_DIR` | 含 `tieba-prime.db` 与 `master.key` 的源数据目录；默认依次探测 `~/.local/share/tieba-prime`、`~/.tieba-prime` |
| `--out-dir <path>` | — | 输出 `report.json`、`server.log` 与 `screenshots/`；未传则写入 `os.tmpdir()` 下的新建目录 |
| `--playwright-module <path>` | `TIEBA_PRIME_PLAYWRIGHT_MODULE` | Playwright 模块路径；默认依次尝试 `tests/e2e/node_modules/playwright`、`playwright`、`@playwright/test` |
| `--port-api <port>` | — | API 服务端口（默认自动选择空闲端口） |
| `--port-web <port>` | — | 前端静态服务端口（默认自动选择空闲端口） |
| `--only <ids>` | — | 逗号分隔的套件 ID：`home,thread,search,profile,modhub,assistant,messages,settings` |
| `--shots <mode>` | — | 截图策略：`key`（关键帧+全部失败项，默认）、`fail`（仅失败项）、`all`（全部） |
| `--check-touch-targets` | — | 当可见交互热区小于 `28px` 时记为 `FAIL` |
| `--keep-tmp` | — | 退出后保留临时数据副本（仅调试用） |
| `-h, --help` | — | 打印帮助并退出 |

### 如何查看结果

- **终端汇总表**：按 `STATUS` / `SUITE` / `CHECK` / `VIEWPORT` / `DETAIL` 输出每一项的 `PASS` / `FAIL` / `SKIP` 和实测原因（例如 `DIALOG_CLIPPED_BOTTOM(800>390)`、`FOCUS_OUT_OF_VIEW(...)`、`FLOOR_REPLY_HEIGHT_LOW(...)`、`PROFILE_TAB_HEIGHT_LOW(...)`、`DM_THREAD_LOST_ON_ROTATION`）。
- **`report.json`**：位于 `<out-dir>/report.json`，包含：
  - `config`：运行配置（不含任何凭据）与 `testGuardActive: true`
  - `summary`：通过/失败/跳过计数、拦截写请求数、控制台/页面/API 错误数
  - `blockedRequests`：被 Playwright 安全拦截的写请求（仅方法与路径）
  - `checks[]`：每项的 DOM 几何指标（视口、`visualViewport`、焦点框、CTA 框、重叠、触控热区、专用高度指标）与相对截图路径
- **`screenshots/`**：关键帧与所有失败项的 2× DPR 截图，可直接肉眼复核。
- **退出码**：`0` 全部通过；`1` 存在失败项或未预期错误；`2` 参数错误、缺少依赖或安全围栏校验未通过。

---

## 2. 贴吧真号写操作冒烟测试 (`smoke_real_tieba`)

只使用专门的测试吧和未被封禁的测试小号。通过当前进程环境提供以下变量，请勿写入仓库、终端历史或日志。

- 账号凭据为 `TIEBA_PRIME_TEST_BDUSS` 和 `TIEBA_PRIME_TEST_STOKEN`。
- 测试吧编号为 `TIEBA_PRIME_TEST_FID`，小号头像标识为 `TIEBA_PRIME_TEST_TARGET_PORTRAIT`。
- 另外配置 `TIEBA_PRIME_TEST_ALLOWED_FIDS` 和 `TIEBA_PRIME_TEST_ALLOWED_TARGETS`。两者各自用英文逗号分隔，必须分别包含测试吧编号和小号头像标识。测试会强制打开安全围栏。

在仓库根目录执行 `cargo test -p tieba-prime-tieba --test smoke_real_tieba -- --ignored`。

测试先核实原封禁状态，再分轮执行 1 天和超级会员 90 天封禁。每轮结束会尝试解封并重新核对列表。网络错误和测试断言失败也会进入清理步骤。不要强制停止进程。进程被杀、持续断网或凭据失效时无法保证远端回滚，请在贴吧封禁列表中核实并手动解封测试小号。

---

## 3. 持久化两级验证工作流（AST 盘点 + 视觉审计）

仓库提供零新增依赖、可复用的两级质量闭环，将快速确定性检查与发版前真号视觉验收解耦：

### 第一级：Fast CI 确定性覆盖（无真号）

1. **UI 屏幕状态与真实 DOM 事件 AST 盘点**（`tests/e2e/helpers/ui-ast-inventory.mjs`）
   - 直接使用 `apps/web` 内置的 `svelte/compiler` 在 `<1s` 内扫描全部 `.svelte`/`.ts`/`.js`，零硬编码输出 Tier 1–4 屏幕状态与全部 DOM 事件绑定。
   - 提供 `RUNTIME_EVENT_TRACER_INIT_SCRIPT` 注入 Playwright，实时统计已触发事件、监听器异常及 AST 盲区事件。
   ```bash
   node tests/e2e/helpers/ui-ast-inventory.mjs --summary
   node tests/e2e/helpers/ui-ast-inventory.mjs --json
   node tests/e2e/helpers/ui-ast-inventory.mjs --markdown
   ```
2. **控件与事件审计**：`controls_audit.spec.ts`
3. **视觉回归门禁**：`visual-gate.spec.ts`

### 第二级：发版前真号 + 真事件 + LLM-Vision 验收

1. 运行 `mobile-touch-ime.mjs` 采集真实账号、触控与软键盘（IME）场景的 2× DPR 截图：
   ```bash
   node tests/real-smoke/mobile-touch-ime.mjs --shots key --out-dir /tmp/tp-real-smoke
   ```
2. 运行 **`vision-audit.mjs`** 执行持久化视觉审计（内置 **SHA-256 帧缓存**，未变化截图零请求瞬时复用）：
   - **Mode A — Live Vision LLM API**（设置 `VISION_BASE_URL` 与 `VISION_MODEL`，鉴权 token 默认读取 `OPENAI_API_KEY` 或 `VISION_AUTH_ENV` 指定的环境变量，从不打印密钥）：
     ```bash
     VISION_BASE_URL=https://api.openai.com/v1 \
     VISION_MODEL=gpt-4o \
     node tests/real-smoke/vision-audit.mjs \
       --dir /tmp/tp-real-smoke/screenshots \
       --out-dir tests/real-smoke/artifacts/vision \
       --concurrency 3 \
       --fail-on-p1
     ```
     产出 `VISION_AUDIT_REPORT.md`、`VISION_AUDIT_REPORT.json` 与 `vision-cache.json`。
   - **Mode B — 离线多模态审查包（`--prepare-bundle` 或未配置外部接口）**：
     扫描 PNG、基于 SHA-256 去重、直接解析 PNG IHDR 分辨率并标记异常（0 字节/损坏/小于 10KB 疑似白屏），产出带 `file://` 链接与 8 维评分清单的 `VISION_REVIEW_BUNDLE.md` 与 `.json`，便于代理/人工直接复核：
     ```bash
     node tests/real-smoke/vision-audit.mjs \
       --dir /tmp/tp-real-smoke/screenshots \
       --out-dir tests/real-smoke/artifacts/vision \
       --prepare-bundle
     ```

| `vision-audit.mjs` 参数 | 说明 |
| --- | --- |
| `--dir <dir>` | 递归扫描截图目录中的 `.png` |
| `--manifest <file>` | 读取包含截图路径的 JSON 清单 |
| `--out-dir <dir>` | 报告输出目录（默认 `tests/real-smoke/artifacts/vision`） |
| `--cache <path>` | SHA-256 缓存路径（默认 `<out-dir>/vision-cache.json`） |
| `--concurrency <n>` | 并发 Vision LLM 请求数（默认 `3`） |
| `--max-images <n>` | 限制最多审计的去重截图数 |
| `--prepare-bundle` | 强制使用离线多模态审查包模式（Mode B） |
| `--fail-on-p1` | 发现 P0/P1 视觉问题（或损坏 PNG）时以退出码 `1` 结束 |
| `-h, --help` | 打印帮助并退出 |

## 深度真实场景矩阵（`--scenarios`）

`mobile-touch-ime.mjs` 在保留全部原有移动触控与软键盘避让检查的基础上，新增 `--scenarios <csv>` 参数（默认 `all`，传 `none` 可跳过）和 `--self-check` 纯本地无网络自检参数。场景模块位于 `tests/real-smoke/scenarios/`：

1. **`unfollowed_forum_matrix`**：读取 `GET /api/forums` 基线 → 搜索真实未关注吧 → 验证无 `BindForumDialog` 弹窗墙 → 遍历 `sort=0`（回复）/ `sort=1`（发布）/ `sort=2`（热门）/ `good_only`（精品）与 `fid=0` + `fname` 路径 → 校验 0 HTTP 5xx、0 解码/编号不符报错，且结束后 `forumsCountDelta === 0`（零污染）。
2. **`cold_restart_0ms_cache`**：预热推荐/热点/进吧/消息（含私信）/收藏/浏览历史并确认 `localStorage` 中 `tieba_prime_swr_v2:*` 存在 → 关闭 `page` 保留 `BrowserContext` 模拟真实杀进程重开 → 安装 `MutationObserver` 断言 `< 250ms` 呈现缓存且 **0 骨架屏闪屏**。
3. **`media_gestures_and_long_image`**：真实优先（`source: "real"`），若采样流无对应媒体则显式标注 `source: "synthetic_probe"` 做纯本地只读探针：
   - Lightbox 三图跟手滑动（滑动中采样 `translate3d` 非零偏移 + 切页）；
   - 长图全宽纵向滚动模式（宽度贴齐视口、滚动正常、非顶部下滑不误关灯箱、顶部下滑正常触发关闭位移）；
   - VideoPlayer 手势（横向拖进度 HUD、右侧音量 HUD、左侧亮度 scrim/HUD、长按 `>= 450ms` `2.0×` 倍速、双击暂停/播放、双指捏合缩放 `> 1.0`）。
4. **`deeplink_smart_paste_matrix`**：在 `SearchBarHeader` 与只读 `POST /api/links/resolve` 同时验证 4 类链接（帖子 `see_lz=1`、GBK 编码 `/f?kw=%C9%E3%D3%B0`、`com.baidu.tieba://unidispatch/pb?tid=...`、中文分享混合文案），断言 `search-smart-link-pill` 无乱码且点击无弹窗墙/5xx。
5. **`sign_bar_and_dossier`**：严格只读验证 `tp.signDoneSeen.<accountKey>` 一次展示与 `<= 10_000ms` 自动隐藏（未全签时走显式标记的 `synthetic_probe` 路由拦截验证，绝不发起真签到）；并只读打开真实用户档案抽屉校验无 5xx 与无横向溢出。

运行结束会在 `--out-dir` 额外输出：
- `summary.json`（含 `PASS/FAIL/SKIP`、`real` vs `synthetic_probe` 标记、HTTP 4xx/5xx、骨架闪屏次数、`forumsCountDelta` 与 AST 分母）
- `scenario-ast-report.md`（按视图与场景汇总的 Markdown 报告）
