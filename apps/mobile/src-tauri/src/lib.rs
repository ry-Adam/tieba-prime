//! 贴吧 Prime 移动端（Tauri 2 Android/iOS 入口）

use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

pub mod bridge;

pub use bridge::{
    LocalServerInfo, LoginCookieResult, MobileBridgeState, NativeNotificationPayload,
};

/// Android 后台保活与自启动状态（与 Kotlin `TiebaPrimeBridgePlugin` 返回字段对齐）
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoStartOpenResult {
    pub opened: bool,
    pub target: String,
}

/// Android 待消费深链（来自通知 `EXTRA_DEEP_LINK` 或 `tiebaprime://open`）
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingDeepLinkResult {
    #[serde(default)]
    pub deep_link: Option<String>,
    #[serde(default)]
    pub pending: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundPatrolStatus {
    pub supported: bool,
    pub enabled: bool,
    pub auto_start_on_boot: bool,
    pub service_running: bool,
    pub notification_granted: bool,
    pub ignoring_battery_optimizations: bool,
    pub status_text: String,
}

impl BackgroundPatrolStatus {
    #[cfg(not(target_os = "android"))]
    pub fn unsupported() -> Self {
        Self {
            supported: false,
            enabled: false,
            auto_start_on_boot: false,
            service_running: false,
            notification_granted: false,
            ignoring_battery_optimizations: false,
            status_text: "当前平台不支持 Android 后台保活".to_string(),
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SaveFileResult {
    pub ok: bool,
    pub location: String,
    pub filename: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartAudioRecordingResult {
    pub ok: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StopAudioRecordingResult {
    pub ok: bool,
    pub audio_base64: String,
    pub mime_type: String,
    pub filename: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeSpeechRecognitionResult {
    pub ok: bool,
    pub text: String,
    pub cancelled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

static EMBEDDED_CORE: OnceLock<Arc<MobileBridgeState>> = OnceLock::new();
static EMBEDDED_CORE_INIT: Mutex<()> = Mutex::new(());

/// 进程级单例启动/复用内嵌 Rust 核心。
///
/// 无论由 `tauri::Builder::setup`（用户打开界面）还是由 Android `PatrolForegroundService`
/// （开机自启/杀后台拉活的无界面场景）率先触发，都共享同一个端口、令牌、运行时线程与 SQLite 数据库。
/// 首次启动失败不会污染 `OnceLock`，后续重试仍可正常恢复。
pub fn ensure_embedded_core_started(data_dir: PathBuf) -> anyhow::Result<Arc<MobileBridgeState>> {
    if let Some(existing) = EMBEDDED_CORE.get() {
        if existing.data_dir() != data_dir.as_path() {
            tracing::warn!(
                running_dir = %existing.data_dir().display(),
                requested_dir = %data_dir.display(),
                "复用进程内嵌核心时检测到数据目录不一致，保持既有运行实例"
            );
        }
        existing
            .ensure_server_info()
            .map_err(|err| anyhow::anyhow!(err))?;
        return Ok(Arc::clone(existing));
    }

    let _guard = EMBEDDED_CORE_INIT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(existing) = EMBEDDED_CORE.get() {
        if existing.data_dir() != data_dir.as_path() {
            tracing::warn!(
                running_dir = %existing.data_dir().display(),
                requested_dir = %data_dir.display(),
                "复用进程内嵌核心时检测到数据目录不一致，保持既有运行实例"
            );
        }
        existing
            .ensure_server_info()
            .map_err(|err| anyhow::anyhow!(err))?;
        return Ok(Arc::clone(existing));
    }

    let state = bridge::start_embedded_core(data_dir)?;
    let _ = EMBEDDED_CORE.set(Arc::clone(&state));
    Ok(state)
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_tiebaprime_app_PatrolForegroundService_nativeEnsureEmbeddedCore(
    mut env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
    data_dir: jni::objects::JString<'_>,
) -> jni::sys::jboolean {
    let dir: String = match env.get_string(&data_dir) {
        Ok(s) => s.into(),
        Err(err) => {
            tracing::error!(error = %err, "JNI 读取后台核心 dataDir 参数失败");
            return jni::sys::JNI_FALSE;
        }
    };
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        tracing::error!("JNI 收到空的 dataDir，拒绝启动后台内嵌核心");
        return jni::sys::JNI_FALSE;
    }

    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        ensure_embedded_core_started(PathBuf::from(trimmed))
    })) {
        Ok(Ok(_)) => jni::sys::JNI_TRUE,
        Ok(Err(err)) => {
            tracing::error!(error = %err, "Android 后台服务启动内嵌核心失败");
            jni::sys::JNI_FALSE
        }
        Err(_) => {
            tracing::error!("Android 后台服务启动内嵌核心发生 panic");
            jni::sys::JNI_FALSE
        }
    }
}

#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_com_tiebaprime_app_PatrolForegroundService_nativeGetStatusLine(
    env: jni::JNIEnv<'_>,
    _class: jni::objects::JClass<'_>,
) -> jni::sys::jstring {
    let text = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        EMBEDDED_CORE
            .get()
            .map(|state| state.status_line())
            .unwrap_or_else(|| "本地引擎启动中…".to_string())
    }))
    .unwrap_or_else(|_| "本地引擎状态读取异常".to_string());

    env.new_string(&text)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

#[cfg(any(target_os = "android", target_os = "ios", feature = "tauri-runtime"))]
mod tauri_shell {
    use std::sync::Arc;

    use tauri::{AppHandle, Manager, State};
    use tieba_prime_domain::AccountRole;

    #[cfg(target_os = "android")]
    use crate::bridge::LoginCookieResult;
    use crate::bridge::{self, LocalServerInfo, MobileBridgeState};
    use crate::{
        AutoStartOpenResult, BackgroundPatrolStatus, NativeSpeechRecognitionResult,
        PendingDeepLinkResult, SaveFileResult, StartAudioRecordingResult,
        StopAudioRecordingResult, ensure_embedded_core_started,
    };

    #[cfg(target_os = "android")]
    const BRIDGE_PLUGIN_IDENTIFIER: &str = "com.tiebaprime.app";
    #[cfg(target_os = "android")]
    const BRIDGE_PLUGIN_CLASS: &str = "TiebaPrimeBridgePlugin";

    #[cfg(target_os = "android")]
    pub struct TiebaBridgePluginHandle<R: tauri::Runtime>(pub tauri::plugin::PluginHandle<R>);

    fn build_bridge_plugin<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
        tauri::plugin::Builder::new("tieba-prime-bridge")
            .setup(|app, api| {
                #[cfg(target_os = "android")]
                {
                    let handle =
                        api.register_android_plugin(BRIDGE_PLUGIN_IDENTIFIER, BRIDGE_PLUGIN_CLASS)?;
                    app.manage(TiebaBridgePluginHandle(handle));
                }
                let _ = (app, api);
                Ok(())
            })
            .build()
    }

    #[tauri::command]
    pub fn get_local_server_info(
        state: State<'_, Arc<MobileBridgeState>>,
    ) -> Result<LocalServerInfo, String> {
        state.ensure_server_info()
    }

    #[tauri::command]
    pub async fn import_browser_cookies(
        state: State<'_, Arc<MobileBridgeState>>,
        bduss: String,
        stoken: Option<String>,
        role: Option<AccountRole>,
    ) -> Result<serde_json::Value, String> {
        state
            .import_browser_cookies(bduss, stoken, role.unwrap_or(AccountRole::Moderator))
            .await
    }

    #[tauri::command]
    pub async fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
        let validated = bridge::validate_external_url(&url)?;
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let payload = serde_json::json!({ "url": validated.as_str() });
                let _: serde_json::Value = plugin
                    .0
                    .run_mobile_plugin("openExternalUrl", payload)
                    .map_err(|err| format!("打开外部链接失败：{err}"))?;
                return Ok(());
            }
        }
        let _ = (app, validated);
        Err("当前平台暂未接入系统浏览器跳转能力".to_string())
    }

    #[tauri::command]
    pub async fn open_tieba_login(
        app: AppHandle,
        state: State<'_, Arc<MobileBridgeState>>,
        role: Option<AccountRole>,
        clear_cookies: Option<bool>,
    ) -> Result<serde_json::Value, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let payload = serde_json::json!({
                    "clearCookies": clear_cookies.unwrap_or(false)
                });
                let result: LoginCookieResult = plugin
                    .0
                    .run_mobile_plugin("openTiebaLogin", payload)
                    .map_err(|err| format!("打开贴吧登录页失败：{err}"))?;
                // 在 Rust 内直接完成导入，严禁把原始 BDUSS / STOKEN 返回给 Web 层。
                return state
                    .import_browser_cookies(
                        result.bduss,
                        result.stoken,
                        role.unwrap_or(AccountRole::Moderator),
                    )
                    .await;
            }
        }
        let _ = (app, state, role, clear_cookies);
        Err("当前平台不支持内嵌网页登录，请使用扫码或手动导入".to_string())
    }

    fn serialize_deep_link(deep_link: Option<serde_json::Value>) -> Option<String> {
        deep_link.and_then(|value| match value {
            serde_json::Value::Null => None,
            serde_json::Value::String(s) => {
                let trimmed = s.trim().to_string();
                if trimmed.is_empty() { None } else { Some(trimmed) }
            }
            other => serde_json::to_string(&other).ok(),
        })
    }

    #[tauri::command]
    pub async fn show_native_notification(
        app: AppHandle,
        title: String,
        body: String,
        deep_link: Option<serde_json::Value>,
        sound: Option<bool>,
    ) -> Result<(), String> {
        let plugin_payload = serde_json::json!({
            "title": title,
            "body": body,
            "deep_link": serialize_deep_link(deep_link),
            "sound": sound.unwrap_or(true),
        });
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let _: serde_json::Value = plugin
                    .0
                    .run_mobile_plugin("showNotification", plugin_payload)
                    .map_err(|err| format!("发送系统通知失败：{err}"))?;
                return Ok(());
            }
        }
        let _ = (app, plugin_payload);
        Ok(())
    }

    #[tauri::command]
    pub async fn show_notification(
        app: AppHandle,
        title: String,
        body: String,
        deep_link: Option<serde_json::Value>,
        sound: Option<bool>,
    ) -> Result<(), String> {
        show_native_notification(app, title, body, deep_link, sound).await
    }

    #[tauri::command]
    pub async fn save_file(
        app: AppHandle,
        filename: String,
        mime_type: String,
        data_base64: String,
    ) -> Result<SaveFileResult, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let payload = serde_json::json!({
                    "filename": filename,
                    "mimeType": mime_type,
                    "dataBase64": data_base64,
                });
                let result: SaveFileResult = plugin
                    .0
                    .run_mobile_plugin("saveFile", payload)
                    .map_err(|err| format!("保存文件失败：{err}"))?;
                return Ok(result);
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (app, filename, mime_type, data_base64);
            Err("仅 Android 端支持原生保存文件".to_string())
        }
    }

    /// 取走并清空 Android 侧待消费深链队列（兼顾冷启动与早到达场景）
    #[tauri::command]
    pub async fn take_pending_deep_link(app: AppHandle) -> Result<PendingDeepLinkResult, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                return plugin
                    .0
                    .run_mobile_plugin("takePendingDeepLink", serde_json::json!({}))
                    .map_err(|err| format!("读取并清空待消费深链失败：{err}"));
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            Ok(PendingDeepLinkResult::default())
        }
    }

    /// 非破坏性查看 Android 侧待消费深链队列
    #[tauri::command]
    pub async fn get_pending_deep_link(app: AppHandle) -> Result<PendingDeepLinkResult, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                return plugin
                    .0
                    .run_mobile_plugin("getPendingDeepLink", serde_json::json!({}))
                    .map_err(|err| format!("读取待消费深链失败：{err}"));
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            Ok(PendingDeepLinkResult::default())
        }
    }

    #[tauri::command]
    pub async fn set_system_bars_theme(app: AppHandle, theme: String) -> Result<(), String> {
        let plugin_payload = serde_json::json!({ "theme": theme });
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let _: serde_json::Value = plugin
                    .0
                    .run_mobile_plugin("setSystemBarsTheme", plugin_payload)
                    .map_err(|err| format!("同步系统栏主题失败：{err}"))?;
                return Ok(());
            }
        }
        let _ = (app, plugin_payload);
        Ok(())
    }

    #[tauri::command]
    pub async fn get_background_patrol_status(
        app: AppHandle,
    ) -> Result<BackgroundPatrolStatus, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                return plugin
                    .0
                    .run_mobile_plugin("getBackgroundPatrolStatus", serde_json::json!({}))
                    .map_err(|err| format!("读取后台保活状态失败：{err}"));
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            Ok(BackgroundPatrolStatus::unsupported())
        }
    }

    #[tauri::command]
    pub async fn set_background_patrol_enabled(
        app: AppHandle,
        enabled: bool,
    ) -> Result<BackgroundPatrolStatus, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                return plugin
                    .0
                    .run_mobile_plugin(
                        "setBackgroundPatrolEnabled",
                        serde_json::json!({ "enabled": enabled }),
                    )
                    .map_err(|err| format!("切换后台保活失败：{err}"));
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (app, enabled);
            Ok(BackgroundPatrolStatus::unsupported())
        }
    }

    #[tauri::command]
    pub async fn set_background_auto_start(
        app: AppHandle,
        enabled: bool,
    ) -> Result<BackgroundPatrolStatus, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                return plugin
                    .0
                    .run_mobile_plugin(
                        "setBackgroundAutoStart",
                        serde_json::json!({ "enabled": enabled }),
                    )
                    .map_err(|err| format!("切换开机自启设置失败：{err}"));
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (app, enabled);
            Ok(BackgroundPatrolStatus::unsupported())
        }
    }

    #[tauri::command]
    pub async fn set_background_patrol_summary(
        app: AppHandle,
        summary: String,
    ) -> Result<(), String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let _: serde_json::Value = plugin
                    .0
                    .run_mobile_plugin(
                        "setBackgroundPatrolSummary",
                        serde_json::json!({ "summary": summary }),
                    )
                    .map_err(|err| format!("同步后台状态摘要失败：{err}"))?;
            }
        }
        let _ = (app, summary);
        Ok(())
    }

    #[tauri::command]
    pub async fn request_battery_optimization_exemption(app: AppHandle) -> Result<(), String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let _: serde_json::Value = plugin
                    .0
                    .run_mobile_plugin("requestBatteryOptimizationExemption", serde_json::json!({}))
                    .map_err(|err| format!("打开电池优化设置失败：{err}"))?;
                return Ok(());
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            Err("仅 Android 端支持电池优化白名单设置".to_string())
        }
    }

    #[tauri::command]
    pub async fn open_app_notification_settings(app: AppHandle) -> Result<(), String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let _: serde_json::Value = plugin
                    .0
                    .run_mobile_plugin("openAppNotificationSettings", serde_json::json!({}))
                    .map_err(|err| format!("打开系统通知设置失败：{err}"))?;
                return Ok(());
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            Err("仅 Android 端支持打开系统通知设置".to_string())
        }
    }

    #[tauri::command]
    pub async fn open_auto_start_settings(app: AppHandle) -> Result<AutoStartOpenResult, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let res: AutoStartOpenResult = plugin
                    .0
                    .run_mobile_plugin("openAutoStartSettings", serde_json::json!({}))
                    .map_err(|err| format!("打开系统自启动管理页失败：{err}"))?;
                return Ok(res);
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            Err("仅 Android 端支持打开系统自启动管理页".to_string())
        }
    }

    #[tauri::command]
    pub async fn open_app_details_settings(app: AppHandle) -> Result<(), String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let _: serde_json::Value = plugin
                    .0
                    .run_mobile_plugin("openAppDetailsSettings", serde_json::json!({}))
                    .map_err(|err| format!("打开应用详情页失败：{err}"))?;
                return Ok(());
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            Err("仅 Android 端支持打开应用详情页".to_string())
        }
    }

    /// 打开 Android 12+「默认打开 → 支持的链接」设置页（旧版或异常 ROM 自动回退至应用详情页）
    #[tauri::command]
    pub async fn open_app_links_settings(app: AppHandle) -> Result<(), String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let _: serde_json::Value = plugin
                    .0
                    .run_mobile_plugin("openAppLinksSettings", serde_json::json!({}))
                    .map_err(|err| format!("打开默认打开链接设置失败：{err}"))?;
                return Ok(());
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            Err("仅 Android 端支持打开默认打开链接设置".to_string())
        }
    }

    #[tauri::command]
    pub async fn start_audio_recording(
        app: AppHandle,
    ) -> Result<StartAudioRecordingResult, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let res: StartAudioRecordingResult = plugin
                    .0
                    .run_mobile_plugin("startAudioRecording", serde_json::json!({}))
                    .map_err(|err| format!("启动原生录音失败：{err}"))?;
                return Ok(res);
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            Err("仅 Android 端支持原生录音".to_string())
        }
    }

    #[tauri::command]
    pub async fn stop_audio_recording(
        app: AppHandle,
        cancel: Option<bool>,
    ) -> Result<StopAudioRecordingResult, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let res: StopAudioRecordingResult = plugin
                    .0
                    .run_mobile_plugin(
                        "stopAudioRecording",
                        serde_json::json!({ "cancel": cancel.unwrap_or(false) }),
                    )
                    .map_err(|err| format!("停止原生录音失败：{err}"))?;
                return Ok(res);
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (app, cancel);
            Err("仅 Android 端支持原生录音".to_string())
        }
    }

    #[tauri::command]
    pub async fn recognize_speech_native(
        app: AppHandle,
        language: Option<String>,
    ) -> Result<NativeSpeechRecognitionResult, String> {
        #[cfg(target_os = "android")]
        {
            if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                let lang = language
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("zh-CN");
                let res: NativeSpeechRecognitionResult = plugin
                    .0
                    .run_mobile_plugin(
                        "recognizeSpeechNative",
                        serde_json::json!({ "language": lang }),
                    )
                    .map_err(|err| format!("启动系统语音识别失败：{err}"))?;
                return Ok(res);
            }
            return Err("Android 原生桥接插件尚未就绪".to_string());
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = (app, language);
            Err("仅 Android 端支持原生语音识别".to_string())
        }
    }

    pub fn run() {
        tauri::Builder::default()
            .plugin(build_bridge_plugin())
            .setup(|app| {
                let data_dir = app
                    .path()
                    .app_data_dir()
                    .map_err(|err| anyhow::anyhow!("获取应用数据目录失败：{err}"))?;
                #[cfg(target_os = "android")]
                if let Some(plugin) = app.try_state::<TiebaBridgePluginHandle<tauri::Wry>>() {
                    let payload = serde_json::json!({ "dataDir": data_dir.to_string_lossy() });
                    if let Err(err) = plugin
                        .0
                        .run_mobile_plugin::<serde_json::Value>("syncPatrolDataDir", payload)
                    {
                        tracing::warn!(error = %err, "同步后台保活 dataDir 到 SharedPreferences 失败");
                    }
                }
                let state = ensure_embedded_core_started(data_dir)?;
                app.manage(state);
                Ok(())
            })
            .invoke_handler(tauri::generate_handler![
                get_local_server_info,
                import_browser_cookies,
                open_external_url,
                open_tieba_login,
                show_native_notification,
                show_notification,
                save_file,
                take_pending_deep_link,
                get_pending_deep_link,
                set_system_bars_theme,
                get_background_patrol_status,
                set_background_patrol_enabled,
                set_background_auto_start,
                set_background_patrol_summary,
                request_battery_optimization_exemption,
                open_app_notification_settings,
                open_auto_start_settings,
                open_app_details_settings,
                open_app_links_settings,
                start_audio_recording,
                stop_audio_recording,
                recognize_speech_native,
            ])
            .run(tauri::generate_context!())
            .expect("启动贴吧 Prime 移动端壳失败");
    }
}

#[cfg(any(target_os = "android", target_os = "ios", feature = "tauri-runtime"))]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri_shell::run();
}

/// 非移动/未启用桌面窗口运行时时的检查与无头自检入口
#[cfg(not(any(target_os = "android", target_os = "ios", feature = "tauri-runtime")))]
pub fn run() {
    let data_dir = std::env::var_os("TIEBA_PRIME_DATA_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("tieba-prime-mobile-headless"));
    match ensure_embedded_core_started(data_dir) {
        Ok(state) => {
            let info = state.server_info();
            println!(
                "tieba-prime-mobile headless check ready: {} (mode={})",
                info.base_url, info.mode
            );
            state.shutdown();
        }
        Err(err) => {
            eprintln!("启动移动端内嵌核心失败：{err}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn ensure_embedded_core_started_returns_same_singleton_instance() {
        let dir = std::env::temp_dir().join(format!("tieba-prime-mobile-singleton-{}", Uuid::new_v4()));
        let first = ensure_embedded_core_started(dir.clone()).unwrap();
        let second = ensure_embedded_core_started(dir.clone()).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(first.server_info().port, second.server_info().port);
        assert_eq!(
            first.server_info().local_token,
            second.server_info().local_token
        );
        // 测试结束后主动停服并清理临时目录（进程内单例本身保留 Arc）
        first.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_deep_link_result_deserializes_empty_null_and_populated() {
        let empty: PendingDeepLinkResult = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, PendingDeepLinkResult::default());

        let null_val: PendingDeepLinkResult =
            serde_json::from_str(r#"{"deepLink":null,"pending":[]}"#).unwrap();
        assert_eq!(null_val.deep_link, None);
        assert!(null_val.pending.is_empty());

        let populated: PendingDeepLinkResult = serde_json::from_str(
            r#"{"deepLink":"tiebaprime://open?route=/reviews","pending":["{\"tid\":1}","tiebaprime://open?route=/reviews"]}"#,
        )
        .unwrap();
        assert_eq!(
            populated.deep_link.as_deref(),
            Some("tiebaprime://open?route=/reviews")
        );
        assert_eq!(populated.pending.len(), 2);
    }
}
