# 贡献指南

欢迎为 **贴吧 Prime (Tieba Prime)** 提交 Issue、改进文档或贡献代码。

## 1. 本地环境准备

- **Rust**：1.88+（Edition 2024），建议同时安装 `rustfmt` 与 `clippy`
- **Node.js**：22+
- **pnpm**：12+（仓库 `packageManager` 锁定 `pnpm@12.14.0`）
- **系统依赖**：无需 OpenSSL 开发库，项目使用纯 Rust `rustls` TLS 栈

安装依赖与启动开发：

```bash
pnpm install
cargo run -p tieba-prime
pnpm dev:web
```

## 2. 提交前检查

提交 Pull Request 之前，建议运行仓库自带的质量门禁脚本：

```bash
bash scripts/quality-gate.sh
```

脚本包含以下检查步骤：
- Rust workspace 单元测试与 `ts-rs` 类型导出
- 锁文件原生依赖检查（禁用 `openssl`、`openssl-sys`、`native-tls`、`libwebp-sys`、`opencv`、`zbar-sys`）
- 界面文案禁用术语与原生浏览器弹窗扫描
- 前后端 HTTP 路由与 API 调用契约校验
- Web 静态检查（`oxlint`、`eslint`、`svelte-check`）、单元测试与构建（依赖已安装时执行）
- E2E TypeScript 类型检查（依赖已安装时执行）
- 敏感凭据防误提交扫描

也可以单独运行常用检查：

```bash
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --lib
pnpm --filter @tieba-prime/web lint
pnpm --filter @tieba-prime/web check
pnpm --filter @tieba-prime/web test:unit
pnpm --filter @tieba-prime/web build
pnpm --filter @tieba-prime/desktop typecheck
```

## 3. 工程约定

1. **纯 Rust TLS（不含 OpenSSL）**：新增 Rust 依赖须保持 `rustls` TLS 栈，不要引入 `openssl`、`openssl-sys` 或 `native-tls`，以免在 Linux、Windows、macOS 或 Android 交叉编译时引入额外原生库依赖。
2. **前后端类型同步**：共享请求/响应与领域模型定义在 `crates/domain`，通过 `ts-rs` 导出到 `apps/web/src/lib/types/generated/`，不要在前端手写重复的平行接口类型。
3. **不提交真实凭据**：不要在代码、测试、文档、日志或截图中写入真实 `BDUSS`、`STOKEN`、API Key、签名密钥、真实个人目录路径或未脱敏的用户隐私数据。
4. **界面文案规范**：使用简洁、自然的中文，避免把内部工程术语直接暴露到界面上，也不要调用 `window.alert`、`window.confirm` 或 `window.prompt` 等浏览器原生弹窗。
5. **涉及贴吧写接口的测试**：集成写测试须受双白名单环境变量（`TIEBA_PRIME_TEST_ALLOWED_FIDS` 与 `TIEBA_PRIME_TEST_ALLOWED_TARGETS`）约束，并在测试结束后恢复或回滚状态。

## 4. Pull Request 流程

1. Fork 本仓库并从 `main` 创建功能分支（例如 `feat/short-name` 或 `fix/short-name`）。
2. 保持改动范围聚焦，避免混入无关重构或临时产物。
3. 提交前运行 `bash scripts/quality-gate.sh` 及与本次改动相关的测试。
4. 在 PR 描述中说明改动动机、验证方式；涉及界面改动时附上前后对比截图（注意遮挡账号与隐私信息）。
5. 确认提交的代码兼容本项目的 **[AGPL-3.0](./LICENSE)** 协议。

## 5. 问题反馈

- Bug 反馈与功能建议请使用仓库提供的 Issue 模板。
- 安全漏洞请勿公开提交 Issue，请按 [SECURITY.md](./SECURITY.md) 的方式私密披露。
