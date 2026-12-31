//! 移动端与内嵌 Rust 核心桥接层（纯 Rust，不依赖桌面 GUI 库）
//!
//! - 在 `127.0.0.1:0` 启动内嵌 `tieba-prime`，实现单机免服务器直连贴吧
//! - 持久化本地加密主密钥至 App 私有数据目录
//! - 封装网页登录回传的 Cookie 导入请求与外部链接安全校验

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tieba_prime_domain::{AccountRole, CreateAccountRequest};
use tieba_prime::{BoundServer, ServerConfig, start_embedded_server};
use url::Url;
use uuid::Uuid;

/// 移动端内嵌核心连接信息（返回给前端，前端默认直连本地回环，也可在设置中切换远端云端地址）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalServerInfo {
    pub base_url: String,
    pub ws_url: String,
    pub local_token: String,
    pub port: u16,
    pub mode: String,
    pub data_dir: String,
    pub version: String,
    pub running: bool,
}

/// 移动端网页登录插件回传结果（不包含在日志中输出明文凭据）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginCookieResult {
    pub bduss: String,
    pub stoken: Option<String>,
    pub has_stoken: bool,
}

/// 移动端原生通知负载（与后端 `WsEvent::NativeNotify` 结构对齐）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeNotificationPayload {
    pub title: String,
    pub body: String,
    pub deep_link: Option<serde_json::Value>,
    pub sound: bool,
}

struct ServerInstance {
    info: LocalServerInfo,
    /// 保持内嵌核心任务与关闭句柄存活；Drop 时自动释放端口
    bound_server: Option<BoundServer>,
    /// 独立轻量 SQLite 状态查询连接与运行时句柄，供 Android 通知栏 JNI 零 HTTP 开销读取实时巡检摘要
    status_store: Option<tieba_prime::db::Store>,
    rt_handle: Option<tokio::runtime::Handle>,
    /// 托管独立 Tokio 运行时线程与停止信号（Drop/shutdown 时回收线程，防止泄漏）
    runtime_thread: Option<(tokio::sync::oneshot::Sender<()>, std::thread::JoinHandle<()>)>,
}

/// 移动端运行时共享状态
pub struct MobileBridgeState {
    data_dir: PathBuf,
    http: reqwest::Client,
    /// 保护当前内嵌服务实例，支持前台唤醒探针与自动重启自愈
    server: Mutex<ServerInstance>,
}

fn is_port_alive(port: u16) -> bool {
    if port == 0 {
        return false;
    }
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok()
}

fn build_http_client() -> anyhow::Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()?)
}

async fn start_embedded_instance(
    data_dir: &Path,
) -> anyhow::Result<(
    LocalServerInfo,
    BoundServer,
    Option<tieba_prime::db::Store>,
    tokio::runtime::Handle,
)> {
    std::fs::create_dir_all(data_dir)?;
    let master_key = load_or_create_master_key(data_dir)?;
    let local_token = generate_local_token();
    let db_path = data_dir.join("tieba_prime.db");
    let db_url = build_sqlite_url(&db_path);
    let status_db_url = db_url.clone();
    let status_master_key = master_key.clone();

    let config = ServerConfig {
        host: "127.0.0.1".to_string(),
        port: 0,
        database_url: db_url,
        mode: "mobile_local".to_string(),
        admin_password: None,
        local_token: Some(local_token.clone()),
        master_key,
        fixture_mode: false,
    };

    let bound = start_embedded_server(config).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for suffix in ["", "-wal", "-shm"] {
            let candidate = data_dir.join(format!("tieba_prime.db{suffix}"));
            if candidate.exists() {
                let _ = std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o600));
            }
        }
    }
    let status_store = match tieba_prime::db::Store::connect(&status_db_url, &status_master_key).await {
        Ok(store) => Some(store),
        Err(err) => {
            tracing::warn!(error = %err, "初始化移动端实时状态摘要连接失败，将回退至简略文案");
            None
        }
    };
    let rt_handle = tokio::runtime::Handle::current();
    let port = bound.addr.port();
    let info = LocalServerInfo {
        base_url: format!("http://127.0.0.1:{port}"),
        ws_url: format!("ws://127.0.0.1:{port}/api/ws"),
        local_token,
        port,
        mode: "mobile_local".to_string(),
        data_dir: data_dir.display().to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        running: true,
    };

    tracing::info!(
        port,
        mode = "mobile_local",
        "移动端内嵌核心已启动"
    );

    Ok((info, bound, status_store, rt_handle))
}

type StartedInstance = (
    LocalServerInfo,
    BoundServer,
    Option<tieba_prime::db::Store>,
    tokio::runtime::Handle,
);

fn spawn_embedded_instance(
    data_dir: &Path,
) -> anyhow::Result<(
    LocalServerInfo,
    BoundServer,
    Option<tieba_prime::db::Store>,
    tokio::runtime::Handle,
    tokio::sync::oneshot::Sender<()>,
    std::thread::JoinHandle<()>,
)> {
    let dir = data_dir.to_path_buf();
    let (ready_tx, ready_rx) =
        std::sync::mpsc::sync_channel::<anyhow::Result<StartedInstance>>(1);
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();

    // 在独立运行时线程内创建 Tokio 运行时并启动核心，同步/异步调用方均可安全自愈重启
    let handle = std::thread::Builder::new()
        .name("tieba-prime-mobile-rt".to_string())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(err) => {
                    let _ = ready_tx.send(Err(err.into()));
                    return;
                }
            };
            let started = rt.block_on(start_embedded_instance(&dir));
            let ok = started.is_ok();
            let _ = ready_tx.send(started);
            if ok {
                rt.block_on(async move {
                    let _ = stop_rx.await;
                });
            }
        })?;

    match ready_rx.recv() {
        Ok(Ok((info, bound, status_store, rt_handle))) => {
            Ok((info, bound, status_store, rt_handle, stop_tx, handle))
        }
        Ok(Err(err)) => {
            let _ = stop_tx.send(());
            let _ = handle.join();
            Err(err)
        }
        Err(err) => {
            let _ = handle.join();
            Err(anyhow::anyhow!("移动端内嵌核心启动线程异常退出：{err}"))
        }
    }
}

fn stop_instance(instance: &mut ServerInstance) {
    instance.info.running = false;
    instance.status_store.take();
    instance.rt_handle.take();
    if let Some(mut server) = instance.bound_server.take()
        && let Some(tx) = server.shutdown_tx.take()
    {
        let _ = tx.send(true);
    }
    if let Some((stop_tx, handle)) = instance.runtime_thread.take() {
        let _ = stop_tx.send(());
        if handle.thread().id() != std::thread::current().id() {
            let _ = handle.join();
        }
    }
}

impl MobileBridgeState {
    /// 在指定 App 私有数据目录下启动内嵌核心（绑定 `127.0.0.1:0` 自动分配端口）
    pub async fn start(data_dir: PathBuf) -> anyhow::Result<Self> {
        let (info, bound, status_store, rt_handle) = start_embedded_instance(&data_dir).await?;
        let http = build_http_client()?;

        Ok(Self {
            data_dir,
            http,
            server: Mutex::new(ServerInstance {
                info,
                bound_server: Some(bound),
                status_store,
                rt_handle: Some(rt_handle),
                runtime_thread: None,
            }),
        })
    }

    pub fn server_info(&self) -> LocalServerInfo {
        self.server
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .info
            .clone()
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// 直接读取 SQLite 与巡检暂停配置生成后台常驻消息窗实时摘要（零 HTTP 开销）。
    pub fn status_line(&self) -> String {
        let (running, status_store, rt_handle) = {
            let guard = self
                .server
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (
                guard.info.running,
                guard.status_store.clone(),
                guard.rt_handle.clone(),
            )
        };
        if !running {
            return "本地引擎启动中…".to_string();
        }
        let (Some(store), Some(rt_handle)) = (status_store, rt_handle) else {
            return "后台保活就绪 · 本地引擎就绪".to_string();
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            return "后台保活就绪 · 本地引擎就绪".to_string();
        }
        rt_handle
            .block_on(async move {
                tokio::time::timeout(Duration::from_millis(1500), query_status_line(&store)).await
            })
            .unwrap_or_else(|_| "后台保活就绪 · 本地引擎就绪".to_string())
    }

    /// 极速探针检查内嵌服务监听存活；若后台省电策略导致套接字失效，在同一数据目录自动重启
    pub fn ensure_server_info(&self) -> Result<LocalServerInfo, String> {
        let mut guard = self
            .server
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if guard.info.running && is_port_alive(guard.info.port) {
            return Ok(guard.info.clone());
        }
        let old_port = guard.info.port;
        tracing::warn!(old_port, "检测到本地核心监听失效，正在同一数据目录自动重启");
        stop_instance(&mut guard);
        match spawn_embedded_instance(&self.data_dir) {
            Ok((info, bound, status_store, rt_handle, stop_tx, handle)) => {
                tracing::info!(
                    old_port,
                    new_port = info.port,
                    "移动端内嵌核心已自动恢复"
                );
                guard.info = info.clone();
                guard.bound_server = Some(bound);
                guard.status_store = status_store;
                guard.rt_handle = Some(rt_handle);
                guard.runtime_thread = Some((stop_tx, handle));
                Ok(info)
            }
            Err(err) => {
                guard.info.running = false;
                Err(format!("自动重启本地核心失败：{err}"))
            }
        }
    }

    /// 将网页登录取得的 Cookie 转发给内嵌核心的 `/api/accounts/from-browser`
    ///
    /// 注意：严禁在日志或错误信息中回显原始 `bduss` 或 `stoken`。
    pub async fn import_browser_cookies(
        &self,
        bduss: String,
        stoken: Option<String>,
        role: AccountRole,
    ) -> Result<serde_json::Value, String> {
        let trimmed_bduss = bduss.trim().to_string();
        if trimmed_bduss.is_empty() {
            return Err("登录凭据为空，请先完成百度贴吧登录".to_string());
        }
        let cleaned_stoken = stoken
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let has_stoken = cleaned_stoken.is_some();
        let payload = CreateAccountRequest {
            label: None,
            role,
            bduss: trimmed_bduss,
            stoken: cleaned_stoken,
            is_default: Some(true),
        };

        let info = self.ensure_server_info()?;
        let endpoint = format!("{}/api/accounts/from-browser", info.base_url);
        tracing::info!(
            has_stoken,
            role = ?role,
            "正在导入移动端网页登录账号"
        );

        let resp = self
            .http
            .post(&endpoint)
            .bearer_auth(&info.local_token)
            .json(&payload)
            .send()
            .await
            .map_err(|err| format!("连接本地核心失败：{err}"))?;

        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|err| format!("读取本地核心响应失败：{err}"))?;

        if !status.is_success() {
            return Err(format!("导入账号失败（HTTP {}）", status.as_u16()));
        }

        let mut parsed = serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|err| format!("解析账号响应失败：{err}"))?;
        strip_sensitive_fields(&mut parsed);
        Ok(parsed)
    }

    /// 主动停止内嵌核心并回收托管运行时线程（一般仅在退出或单测时调用）
    pub fn shutdown(&self) {
        let mut guard = self
            .server
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        stop_instance(&mut guard);
    }
}

/// 依据巡检暂停状态、启用自动巡检贴吧数与活跃循封数格式化常驻消息窗实况文案。
pub fn format_status_line(paused: bool, patrol_count: usize, loop_count: usize) -> String {
    if paused {
        return match (patrol_count > 0, loop_count > 0) {
            (true, true) => {
                format!("巡检已暂停（{patrol_count} 个贴吧）· 循封 {loop_count} 人 · 本地引擎就绪")
            }
            (true, false) => format!("巡检已暂停（{patrol_count} 个贴吧）· 本地引擎就绪"),
            (false, true) => format!("巡检已暂停 · 循封 {loop_count} 人 · 本地引擎就绪"),
            (false, false) => "巡检已暂停 · 本地引擎就绪".to_string(),
        };
    }
    match (patrol_count > 0, loop_count > 0) {
        (true, true) => {
            format!("巡检中（{patrol_count} 个贴吧）· 循封 {loop_count} 人 · 本地引擎就绪")
        }
        (true, false) => format!("巡检中（{patrol_count} 个贴吧）· 本地引擎就绪"),
        (false, true) => format!("循封执行中（{loop_count} 人）· 本地引擎就绪"),
        (false, false) => "后台保活就绪 · 暂无启用自动巡检的贴吧".to_string(),
    }
}

async fn query_status_line(store: &tieba_prime::db::Store) -> String {
    let paused = store
        .get_system_setting("patrol_paused")
        .await
        .ok()
        .flatten()
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let patrol_count = store
        .list_forums()
        .await
        .map(|forums| forums.into_iter().filter(|f| f.patrol_enabled).count())
        .unwrap_or(0);
    let loop_count = store
        .list_loop_bans(None)
        .await
        .map(|tasks| {
            tasks
                .into_iter()
                .filter(|t| matches!(t.status, tieba_prime_domain::LoopBanStatus::Active))
                .count()
        })
        .unwrap_or(0);
    format_status_line(paused, patrol_count, loop_count)
}

/// 递归剥离可能意外回显的敏感登录凭据字段
pub fn strip_sensitive_fields(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            for key in ["bduss", "stoken", "BDUSS", "STOKEN", "ptoken", "PTOKEN"] {
                map.remove(key);
            }
            for child in map.values_mut() {
                strip_sensitive_fields(child);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                strip_sensitive_fields(item);
            }
        }
        _ => {}
    }
}

impl Drop for MobileBridgeState {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// 生成 64 位十六进制随机会话密钥（由两段 UUIDv4 组成）
pub fn generate_local_token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// 严格校验待打开的外部链接，仅放行不含认证信息的 `http` / `https` 协议链接
pub fn validate_external_url(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("链接地址不能为空".to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "链接格式无效".to_string())?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some_and(|h| !h.trim().is_empty()) => {}
        _ => return Err("出于安全考虑，仅支持打开 http 或 https 网页链接".to_string()),
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("出于安全考虑，链接不允许包含账号密码信息".to_string());
    }
    Ok(parsed)
}

/// 构建适用于 SQLx SQLite 的连接串
pub fn build_sqlite_url(db_path: &Path) -> String {
    let normalized = db_path.display().to_string().replace('\\', "/");
    if normalized.starts_with('/') {
        format!("sqlite://{normalized}?mode=rwc")
    } else {
        format!("sqlite:///{normalized}?mode=rwc")
    }
}

/// 从 App 私有目录读取或生成持久化加密主密钥（Unix 下以 0600 权限原子创建）。
///
/// 若 `master.key` 已存在但损坏、长度不足或无法读取，严禁静默覆盖，
/// 否则会导致 SQLite 中使用旧密钥加密的账号凭据永久无法解密。
pub fn load_or_create_master_key(data_dir: &Path) -> anyhow::Result<String> {
    let key_path = data_dir.join("master.key");
    match std::fs::symlink_metadata(&key_path) {
        Ok(_) => {
            let existing = std::fs::read_to_string(&key_path).map_err(|err| {
                anyhow::anyhow!(
                    "无法读取已存在的加密主密钥 {}（已拒绝覆盖以防已加密凭据丢失）：{err}",
                    key_path.display()
                )
            })?;
            let trimmed = existing.trim();
            if trimmed.len() < 32 {
                anyhow::bail!(
                    "已存在的加密主密钥 {} 损坏或长度无效（实际 {} 字符，至少需要 32 字符）；已拒绝覆盖以防 SQLite 中的已加密凭据永久失效，请恢复或手动处理该文件后重试",
                    key_path.display(),
                    trimmed.len()
                );
            }
            return Ok(trimmed.to_string());
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => {
            anyhow::bail!(
                "无法检查加密主密钥 {}（已拒绝覆盖以防已加密凭据丢失）：{err}",
                key_path.display()
            );
        }
    }

    let new_key = generate_local_token();
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&key_path)
            .map_err(|err| {
                anyhow::anyhow!(
                    "创建加密主密钥 {} 失败（若文件已存在则拒绝覆盖）：{err}",
                    key_path.display()
                )
            })?;
        file.write_all(new_key.as_bytes())?;
        let perms = std::fs::Permissions::from_mode(0o600);
        let _ = std::fs::set_permissions(&key_path, perms);
    }
    #[cfg(not(unix))]
    {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&key_path)
            .map_err(|err| {
                anyhow::anyhow!(
                    "创建加密主密钥 {} 失败（若文件已存在则拒绝覆盖）：{err}",
                    key_path.display()
                )
            })?;
        file.write_all(new_key.as_bytes())?;
    }
    Ok(new_key)
}

/// 包装为可跨线程/状态共享的引用
pub fn start_shared(data_dir: PathBuf) -> anyhow::Result<Arc<MobileBridgeState>> {
    let (info, bound, status_store, rt_handle, stop_tx, handle) =
        spawn_embedded_instance(&data_dir)?;
    let http = build_http_client()?;
    Ok(Arc::new(MobileBridgeState {
        data_dir,
        http,
        server: Mutex::new(ServerInstance {
            info,
            bound_server: Some(bound),
            status_store,
            rt_handle: Some(rt_handle),
            runtime_thread: Some((stop_tx, handle)),
        }),
    }))
}

/// 语义化别名：启动内嵌 Rust 核心并返回可跨 Tauri / JNI 共享的实例
pub fn start_embedded_core(data_dir: PathBuf) -> anyhow::Result<Arc<MobileBridgeState>> {
    start_shared(data_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_external_url_allows_only_http_https() {
        assert!(validate_external_url("https://tieba.baidu.com/").is_ok());
        assert!(validate_external_url("http://127.0.0.1:8080/health").is_ok());
        assert!(validate_external_url("file:///etc/passwd").is_err());
        assert!(validate_external_url("javascript:alert(1)").is_err());
        assert!(validate_external_url("https://user:pass@tieba.baidu.com/").is_err());
        assert!(validate_external_url("").is_err());
        assert!(validate_external_url("https://").is_err());
    }

    #[test]
    fn validate_external_url_allows_github_release_apk() {
        assert!(
            validate_external_url(
                "https://github.com/ry-Adam/tieba-prime/releases/download/v0.1.0/TiebaPrime-arm64.apk"
            )
            .is_ok()
        );
    }

    #[test]
    fn strip_sensitive_fields_removes_nested_credentials() {
        let mut value = serde_json::json!({
            "ok": true,
            "data": {
                "id": "acc-1",
                "bduss": "secret-bduss",
                "stoken": "secret-stoken",
                "nested": [{ "BDUSS": "x", "name": "ok" }]
            }
        });
        strip_sensitive_fields(&mut value);
        assert!(value["data"].get("bduss").is_none());
        assert!(value["data"].get("stoken").is_none());
        assert!(value["data"]["nested"][0].get("BDUSS").is_none());
        assert_eq!(value["data"]["nested"][0]["name"], "ok");
    }

    #[test]
    fn start_shared_reports_real_version_and_shuts_down_cleanly() {
        let dir = std::env::temp_dir().join(format!("tieba-prime-mobile-shared-{}", Uuid::new_v4()));
        let state = start_shared(dir.clone()).unwrap();
        assert_eq!(state.server_info().version, env!("CARGO_PKG_VERSION"));
        assert_eq!(state.server_info().mode, "mobile_local");
        state.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn master_key_persists_across_calls() {
        let dir = std::env::temp_dir().join(format!("tieba-prime-mobile-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let k1 = load_or_create_master_key(&dir).unwrap();
        let k2 = load_or_create_master_key(&dir).unwrap();
        assert_eq!(k1, k2);
        assert_eq!(k1.len(), 64);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("master.key"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn master_key_refuses_to_overwrite_corrupt_or_unreadable_key() {
        let dir =
            std::env::temp_dir().join(format!("tieba-prime-mobile-corrupt-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("master.key");

        // 1. Empty key must error and stay empty
        std::fs::write(&key_path, "").unwrap();
        let err = load_or_create_master_key(&dir).unwrap_err();
        assert!(err.to_string().contains("拒绝覆盖"), "unexpected err: {err}");
        assert_eq!(std::fs::read_to_string(&key_path).unwrap(), "");

        // 2. Truncated key must error and remain untouched
        std::fs::write(&key_path, "too-short-key").unwrap();
        let err = load_or_create_master_key(&dir).unwrap_err();
        assert!(err.to_string().contains("拒绝覆盖"), "unexpected err: {err}");
        assert_eq!(std::fs::read_to_string(&key_path).unwrap(), "too-short-key");

        // 3. Invalid UTF-8 bytes must error and remain untouched
        let raw_bad = [0xffu8, 0xfe, 0x00, 0x01];
        std::fs::write(&key_path, raw_bad).unwrap();
        let err = load_or_create_master_key(&dir).unwrap_err();
        assert!(err.to_string().contains("拒绝覆盖"), "unexpected err: {err}");
        assert_eq!(std::fs::read(&key_path).unwrap(), raw_bad);

        // 4. Unreadable permissions on Unix (when enforced by OS, i.e. non-root)
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let valid_key = "a".repeat(64);
            std::fs::write(&key_path, &valid_key).unwrap();
            std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o000)).unwrap();
            let enforced = std::fs::read_to_string(&key_path).is_err();
            if enforced {
                let err = load_or_create_master_key(&dir).unwrap_err();
                assert!(err.to_string().contains("拒绝覆盖"), "unexpected err: {err}");
            }
            std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(std::fs::read_to_string(&key_path).unwrap(), valid_key);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn embedded_server_binds_ephemeral_loopback_port() {
        let dir = std::env::temp_dir().join(format!("tieba-prime-mobile-srv-{}", Uuid::new_v4()));
        let state = MobileBridgeState::start(dir.clone()).await.unwrap();
        let info = state.server_info();
        assert!(info.running);
        assert!(info.port > 0);
        assert_eq!(info.mode, "mobile_local");
        assert!(info.base_url.starts_with("http://127.0.0.1:"));
        assert!(info.ws_url.starts_with("ws://127.0.0.1:"));
        assert_eq!(info.local_token.len(), 64);
        state.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_server_info_reuses_live_server_and_recovers_after_shutdown() {
        let dir = std::env::temp_dir().join(format!("tieba-prime-mobile-heal-{}", Uuid::new_v4()));
        let state = start_shared(dir.clone()).unwrap();
        let first = state.ensure_server_info().unwrap();
        assert!(first.running);
        assert!(is_port_alive(first.port));

        // 存活期间直接复用原实例
        let reused = state.ensure_server_info().unwrap();
        assert_eq!(reused.port, first.port);
        assert_eq!(reused.local_token, first.local_token);

        // 模拟后台省电导致本地监听失效后自动在同一 data_dir 下重启并轮换 token
        state.shutdown();
        assert!(!state.server_info().running);
        assert!(!is_port_alive(first.port));

        let recovered = state.ensure_server_info().unwrap();
        assert!(recovered.running);
        assert!(recovered.port > 0);
        assert_eq!(recovered.data_dir, first.data_dir);
        assert_ne!(recovered.local_token, first.local_token);
        assert!(is_port_alive(recovered.port));

        state.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn import_browser_cookies_rejects_empty_bduss() {
        let dir = std::env::temp_dir().join(format!("tieba-prime-mobile-ck-{}", Uuid::new_v4()));
        let state = MobileBridgeState::start(dir.clone()).await.unwrap();
        let res = state
            .import_browser_cookies("   ".to_string(), None, AccountRole::Moderator)
            .await;
        assert!(res.is_err());
        state.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_status_line_covers_all_states() {
        assert_eq!(
            format_status_line(false, 2, 3),
            "巡检中（2 个贴吧）· 循封 3 人 · 本地引擎就绪"
        );
        assert_eq!(
            format_status_line(false, 1, 0),
            "巡检中（1 个贴吧）· 本地引擎就绪"
        );
        assert_eq!(
            format_status_line(false, 0, 4),
            "循封执行中（4 人）· 本地引擎就绪"
        );
        assert_eq!(
            format_status_line(false, 0, 0),
            "后台保活就绪 · 暂无启用自动巡检的贴吧"
        );
        assert_eq!(
            format_status_line(true, 2, 1),
            "巡检已暂停（2 个贴吧）· 循封 1 人 · 本地引擎就绪"
        );
        assert_eq!(
            format_status_line(true, 0, 0),
            "巡检已暂停 · 本地引擎就绪"
        );
    }
}
