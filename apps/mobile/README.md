# 贴吧 Prime Android 移动端

基于 **Tauri 2 Android** 内嵌同一套 Rust 核心（`tieba-prime` + `tieba-prime-domain`，使用 `rustls` TLS 栈，不含 OpenSSL 依赖）：

- **本机直连运行**：启动时在后台绑定 `127.0.0.1:0` 自动分配端口（运行模式为 `mobile_local`），数据与加密主密钥保存在 Android App 私有目录。
- **支持切换远端服务**：前端通过 `get_local_server_info()` 获取本机回环地址与随机密钥，也可在设置中改为自建云端服务器地址。
- **内嵌网页登录提取凭据**：通过 `android-plugin/` 中的 `TiebaLoginActivity.kt` 与 `TiebaPrimeBridgePlugin.kt`，在原生内嵌登录页完成百度贴吧登录后提取凭据并同步 `STOKEN`，回传给本地核心存储。

## 目录结构

```text
apps/mobile/
├── README.md
├── android-plugin/
│   ├── AndroidManifest.snippet.xml   # 权限、登录页、服务、接收器与深链配置片段
│   ├── MainActivity.kt               # 主 Activity 与桥接初始化
│   ├── TiebaLoginActivity.kt         # 百度贴吧原生网页登录页
│   ├── TiebaPrimeBridgePlugin.kt     # Tauri 2 Android 桥接插件（登录/外链/系统通知/保活）
│   ├── PatrolForegroundService.kt    # 可选后台保活前台服务
│   ├── PatrolWatchdogJobService.kt   # JobScheduler 拉活任务
│   ├── PatrolBootReceiver.kt         # 开机自启恢复接收器
│   ├── PatrolReviveReceiver.kt       # 心跳闹钟拉活接收器
│   ├── PatrolTileService.kt          # 下拉状态栏快捷磁贴
│   ├── PatrolPrefs.kt                # 保活偏好存储
│   ├── network_security_config.xml   # 网络安全配置
│   ├── themes.xml / themes-night.xml # 明暗主题资源
│   └── res/                          # Android 资源文件
└── src-tauri/
    ├── Cargo.toml                    # 独立 crate，不加入根 workspace
    ├── build.rs                      # 仅在移动目标或启用 tauri-runtime 时执行 tauri_build
    ├── tauri.conf.json               # 应用名「贴吧 Prime」、包名 com.tiebaprime.app
    ├── capabilities/default.json
    └── src/
        ├── bridge.rs                 # 内嵌核心启停、密钥持久化、凭据导入与链接校验
        ├── lib.rs                    # Tauri 2 入口、Command 注册与 JNI 摘要导出
        └── main.rs
```

## 构建与检查

```bash
# 检测环境并验证 Rust 移动端壳链接共享核心
bash scripts/build-android.sh --check-only

# 自动安装缺失的 Android NDK / tauri-cli（需要联网）
bash scripts/build-android.sh --install-deps

# 打包 ARM64 APK（产物输出至 apps/mobile/dist/TiebaPrime-arm64.apk）
bash scripts/build-android.sh
```

> 首次执行 `cargo tauri android init` 生成 `gen/android/` 后，`scripts/build-android.sh` 会将 `android-plugin/` 中的源码与配置同步至 Android 工程，并校验合并后的 `AndroidManifest.xml`。  
> 后台保活能力受各 Android 厂商省电策略影响，仍可能被系统回收；如需长时间无人值守运行巡检或循环封禁，建议使用 Docker / VPS 或桌面端。
