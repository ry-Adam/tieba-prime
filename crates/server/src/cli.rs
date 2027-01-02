//! 命令行参数、数据目录与主密钥解析（与桌面端 `core-process.ts` 使用同一份文件约定）

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use rand::RngCore;

use crate::ServerConfig;
use crate::instance_lock::{database_dir, is_postgres_url, sqlite_file_path};

pub const DEFAULT_MASTER_KEY: &str = "dev-insecure-master-key-change-me";
pub const MASTER_KEY_FILE: &str = "master.key";
pub const DATABASE_FILE: &str = "tieba-prime.db";
pub const DEFAULT_PORT: u16 = if cfg!(feature = "embed-web") {
    18765
} else {
    38123
};
/// 与桌面端一致：短于 32 个字符的密钥文件视为损坏
const MIN_KEY_FILE_CHARS: usize = 32;

pub const HELP: &str = "\
用法: tieba-prime [选项]
选项:
  --host <HOST>                 监听地址 (环境变量 TIEBA_PRIME_HOST，默认 127.0.0.1)
  --port <PORT>                 监听端口 (环境变量 TIEBA_PRIME_PORT，默认 38123；轻享版默认 18765)
  --database-url, --db <URL>    数据库地址或文件路径 (环境变量 TIEBA_PRIME_DATABASE_URL)
  --data-dir <DIR>              数据目录：未另行指定数据库时使用其中的 tieba-prime.db，
                                未另行指定主密钥时读取其中的 master.key
  --open                        启动后强制打开系统默认浏览器
  --no-open                     禁止启动后自动打开浏览器 (环境变量 TIEBA_PRIME_NO_OPEN=1)
  --run-due-once                只处理到期的循环封禁，输出一行结果后退出（不监听端口）
  --include-patrol              与 --run-due-once 同用：再对已开启巡检的贴吧各巡检一轮
  --mode <MODE>                 运行模式 desktop|cloud|mobile (环境变量 TIEBA_PRIME_MODE)
  --fixture-mode [true|false]   启用离线演示回放模式 (环境变量 TIEBA_PRIME_FIXTURE_MODE)
  --local-token <TOKEN>         本地鉴权令牌 (环境变量 TIEBA_PRIME_LOCAL_TOKEN)
  --admin-password <PASSWORD>   云端管理口令 (环境变量 TIEBA_PRIME_ADMIN_PASSWORD)
  --master-key <KEY>            凭据加密主密钥 (环境变量 TIEBA_PRIME_MASTER_KEY)

--run-due-once 退出码: 0 完成或安全跳过，1 内部错误，2 参数错误，3 数据/密钥/锁不可用，
                       4 测试白名单拒绝，5 部分任务失败，6 超时或被终止";

pub struct CliOptions {
    pub config: ServerConfig,
    pub data_dir: Option<PathBuf>,
    pub run_due_once: bool,
    pub include_patrol: bool,
    pub open_browser: bool,
    pub no_open_browser: bool,
    pub show_help: bool,
    /// 主密钥来自参数、环境变量或密钥文件，而不是内置默认值
    pub key_provided: bool,
}

pub fn parse_bool(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

/// 由数据库文件路径生成地址；路径中的保留字符需要编码，否则会被当成查询参数
fn sqlite_url_for(file: &Path) -> String {
    let mut path = file.to_string_lossy().into_owned();
    if cfg!(windows) {
        path = path.replace('\\', "/");
    }
    let path = path
        .replace('%', "%25")
        .replace('?', "%3F")
        .replace('#', "%23");
    if cfg!(windows) && !path.starts_with('/') && path.contains(':') {
        format!("sqlite:///{path}?mode=rwc")
    } else {
        format!("sqlite://{path}?mode=rwc")
    }
}

/// 优先级：命令行参数 > 环境变量 > 数据目录 > 内置默认值
pub fn parse_args<I>(args: I, env: &dyn Fn(&str) -> Option<String>) -> Result<CliOptions>
where
    I: IntoIterator<Item = String>,
{
    let env = |name: &str| env(name).filter(|s| !s.is_empty());
    let mut database_url = env("TIEBA_PRIME_DATABASE_URL");
    let mut master_key = env("TIEBA_PRIME_MASTER_KEY");
    let mut out = CliOptions {
        config: ServerConfig {
            host: env("TIEBA_PRIME_HOST").unwrap_or_else(|| "127.0.0.1".to_string()),
            port: env("TIEBA_PRIME_PORT")
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(DEFAULT_PORT),
            database_url: String::new(),
            mode: env("TIEBA_PRIME_MODE").unwrap_or_else(|| "desktop".to_string()),
            local_token: env("TIEBA_PRIME_LOCAL_TOKEN")
                .filter(|s| !s.trim().is_empty())
                .or_else(|| env("TIEBA_PRIME_API_TOKEN").filter(|s| !s.trim().is_empty())),
            admin_password: env("TIEBA_PRIME_ADMIN_PASSWORD"),
            master_key: String::new(),
            fixture_mode: env("TIEBA_PRIME_FIXTURE_MODE").is_some_and(|v| parse_bool(&v)),
        },
        data_dir: None,
        run_due_once: false,
        include_patrol: false,
        open_browser: false,
        no_open_browser: env("TIEBA_PRIME_NO_OPEN").is_some_and(|v| parse_bool(&v)),
        show_help: false,
        key_provided: false,
    };

    let mut iter = args.into_iter().peekable();
    while let Some(arg) = iter.next() {
        let (key, inline_val) = match arg.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        if let "--help" | "-h" = key.as_str() {
            out.show_help = true;
            continue;
        }
        if key == "--open" && inline_val.is_none() {
            out.open_browser = true;
            continue;
        }
        if key == "--no-open" && inline_val.is_none() {
            out.no_open_browser = true;
            continue;
        }
        // 开关类参数允许省略取值，也接受 true / false
        if let "--fixture-mode" | "--run-due-once" | "--include-patrol" = key.as_str() {
            let raw = inline_val.or_else(|| {
                iter.next_if(|p| matches!(p.as_str(), "true" | "false" | "1" | "0"))
            });
            let on = raw.is_none_or(|v| parse_bool(&v));
            match key.as_str() {
                "--fixture-mode" => out.config.fixture_mode = on,
                "--run-due-once" => out.run_due_once = on,
                _ => out.include_patrol = on,
            }
            continue;
        }
        if !matches!(
            key.as_str(),
            "--host"
                | "--port"
                | "--database-url"
                | "--db"
                | "--data-dir"
                | "--mode"
                | "--local-token"
                | "--admin-password"
                | "--master-key"
        ) {
            return Err(anyhow!("未知命令行参数：{key}"));
        }
        let value = inline_val
            .or_else(|| iter.next())
            .ok_or_else(|| anyhow!("参数 {key} 缺少取值"))?;
        match key.as_str() {
            "--host" => out.config.host = value,
            "--port" => {
                out.config.port = value
                    .parse::<u16>()
                    .context("--port 必须是有效的端口号")?;
            }
            "--database-url" | "--db" => {
                database_url = Some(value).filter(|v| !v.trim().is_empty());
            }
            "--data-dir" => {
                if value.trim().is_empty() {
                    return Err(anyhow!("参数 --data-dir 缺少取值"));
                }
                out.data_dir = Some(PathBuf::from(value));
            }
            "--mode" => out.config.mode = value,
            "--local-token" => out.config.local_token = Some(value),
            "--admin-password" => out.config.admin_password = Some(value),
            _ => master_key = Some(value),
        }
    }
    if out.include_patrol && !out.run_due_once && !out.show_help {
        return Err(anyhow!("--include-patrol 需要与 --run-due-once 同时使用"));
    }

    out.config.database_url = match (database_url, &out.data_dir) {
        (Some(url), _) => url,
        (None, Some(dir)) => sqlite_url_for(&dir.join(DATABASE_FILE)),
        (None, None) => "sqlite://tieba_prime.db".to_string(),
    };
    out.key_provided = master_key.is_some();
    out.config.master_key = master_key.unwrap_or_else(|| DEFAULT_MASTER_KEY.to_string());
    Ok(out)
}

/// 未显式提供主密钥时，从数据目录读取 `master.key`。
///
/// 只有「正常启动 + 全新数据目录」才会生成新密钥；已有数据却找不到密钥时必须停止，
/// 否则会用错误的密钥写入，造成原有凭据无法读取。
pub fn resolve_master_key(opts: &mut CliOptions) -> Result<()> {
    if opts.key_provided {
        return Ok(());
    }
    let dir = match (&opts.data_dir, opts.run_due_once) {
        (Some(dir), _) => Some(dir.clone()),
        (None, true) => database_dir(&opts.config.database_url),
        (None, false) if !opts.config.fixture_mode && !is_postgres_url(&opts.config.database_url) => {
            database_dir(&opts.config.database_url).or_else(|| Some(PathBuf::from(".")))
        }
        (None, false) => return Ok(()),
    };
    if let Some(path) = dir.map(|d| d.join(MASTER_KEY_FILE)) {
        match std::fs::read_to_string(&path) {
            Ok(raw) if raw.trim().chars().count() >= MIN_KEY_FILE_CHARS => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    if let Ok(meta) = std::fs::metadata(&path)
                        && meta.is_file()
                    {
                        let mut perms = meta.permissions();
                        if perms.mode() & 0o077 != 0 {
                            perms.set_mode(0o600);
                            let _ = std::fs::set_permissions(&path, perms);
                        }
                    }
                }
                opts.config.master_key = raw.trim().to_string();
                opts.key_provided = true;
                return Ok(());
            }
            Ok(_) => return Err(anyhow!("主密钥文件内容无效，已停止")),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(anyhow!("主密钥文件无法读取：{}", err.kind())),
        }
        let is_fresh = !is_postgres_url(&opts.config.database_url)
            && sqlite_file_path(&opts.config.database_url).is_none_or(|f| !f.exists());
        let is_legacy_lite = opts.data_dir.is_none()
            && !is_postgres_url(&opts.config.database_url)
            && !opts.config.fixture_mode;
        if !opts.run_due_once && (is_fresh || is_legacy_lite) && !opts.config.fixture_mode {
            opts.config.master_key = create_master_key(&path)?;
            opts.key_provided = true;
            return Ok(());
        }
    }
    if opts.config.fixture_mode {
        return Ok(());
    }
    Err(anyhow!(
        "没有找到主密钥：请检查数据目录，或设置 TIEBA_PRIME_MASTER_KEY"
    ))
}

fn create_master_key(path: &Path) -> Result<String> {
    use std::io::Write;
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let key = hex::encode(bytes);
    let tmp_path = path.with_extension(format!(
        "key.tmp.{}.{}",
        std::process::id(),
        hex::encode(&bytes[..4])
    ));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(&tmp_path)
        .and_then(|mut f| f.write_all(key.as_bytes()).and_then(|()| f.sync_all()))
        .context("写入临时主密钥文件失败")?;
    let link_res = std::fs::hard_link(&tmp_path, path);
    let _ = std::fs::remove_file(&tmp_path);
    link_res.context("保存主密钥失败（目标文件可能已存在，拒绝覆盖）")?;
    Ok(key)
}

pub fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    matches!(h.as_str(), "127.0.0.1" | "localhost" | "::1" | "[::1]")
}

fn should_auto_open_browser_with_platform(
    opts: &CliOptions,
    env: &dyn Fn(&str) -> Option<String>,
    is_embed_web: bool,
    is_linux: bool,
) -> bool {
    if opts.no_open_browser || env("TIEBA_PRIME_NO_OPEN").is_some_and(|v| parse_bool(&v)) {
        return false;
    }
    if opts.open_browser {
        return true;
    }
    if !is_embed_web {
        return false;
    }
    if !is_loopback_host(&opts.config.host) || opts.config.port == 0 {
        return false;
    }
    if opts.config.mode.trim().eq_ignore_ascii_case("desktop_local") {
        return false;
    }
    let has_token = opts
        .config
        .local_token
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        || opts
            .config
            .admin_password
            .as_deref()
            .is_some_and(|s| !s.is_empty())
        || env("TIEBA_PRIME_LOCAL_TOKEN").is_some_and(|s| !s.trim().is_empty())
        || env("TIEBA_PRIME_API_TOKEN").is_some_and(|s| !s.trim().is_empty());
    if has_token {
        return false;
    }
    if env("CI").is_some_and(|s| !s.trim().is_empty()) {
        return false;
    }
    if is_linux {
        let has_display = env("DISPLAY").is_some_and(|s| !s.trim().is_empty())
            || env("WAYLAND_DISPLAY").is_some_and(|s| !s.trim().is_empty());
        if !has_display {
            return false;
        }
    }
    true
}

/// 判定启动后是否自动打开系统默认浏览器，防止桌面 sidecar 或 CI/无头环境误弹。
pub fn should_auto_open_browser(opts: &CliOptions, env: &dyn Fn(&str) -> Option<String>) -> bool {
    should_auto_open_browser_with_platform(
        opts,
        env,
        cfg!(feature = "embed-web"),
        cfg!(target_os = "linux"),
    )
}

/// 判断运行模式是否属于需要强制鉴权与严格 Origin 策略的远端/自托管模式。
pub(crate) fn is_strict_remote_mode(mode: &str) -> bool {
    matches!(
        mode.trim().to_ascii_lowercase().as_str(),
        "cloud" | "cloud_server" | "self_hosted" | "self-hosted"
    )
}

pub fn validate_standalone_config(cfg: &ServerConfig, allow_insecure_no_auth: bool) -> Result<()> {
    let is_cloud = is_strict_remote_mode(&cfg.mode);
    let is_non_loopback = !is_loopback_host(&cfg.host);

    if (is_cloud || is_non_loopback) && !allow_insecure_no_auth {
        let has_local = cfg
            .local_token
            .as_deref()
            .is_some_and(|s| !s.trim().is_empty());
        let has_pw = cfg
            .admin_password
            .as_deref()
            .is_some_and(|s| !s.is_empty());
        if !has_local && !has_pw {
            return Err(anyhow!(
                "安全检查未通过：云端或非回环监听（{}）必须设置 TIEBA_PRIME_ADMIN_PASSWORD 或 TIEBA_PRIME_LOCAL_TOKEN",
                cfg.host
            ));
        }
    }

    if is_cloud
        && crate::crypto::is_weak_or_default_master_key(&cfg.master_key)
        && !allow_insecure_no_auth
    {
        return Err(anyhow!(
            "安全检查未通过：云端模式必须配置高强度 TIEBA_PRIME_MASTER_KEY（至少 12 位且不能使用模板默认值）"
        ));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str], env: &[(&str, &str)]) -> Result<CliOptions> {
        let env: std::collections::HashMap<String, String> = env
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        parse_args(args.iter().map(ToString::to_string), &|k| {
            env.get(k).cloned()
        })
    }

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tp-cli-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn existing_flags_keep_working() {
        let o = parse(
            &[
                "--host",
                "0.0.0.0",
                "--port=99",
                "--mode",
                "cloud",
                "--fixture-mode",
                "--local-token",
                "a=b",
            ],
            &[("TIEBA_PRIME_DATABASE_URL", "postgres://x/y")],
        )
        .unwrap();
        assert_eq!((o.config.host.as_str(), o.config.port), ("0.0.0.0", 99));
        assert_eq!(o.config.local_token.as_deref(), Some("a=b"));
        assert!(o.config.fixture_mode && !o.run_due_once);
        assert_eq!(o.config.database_url, "postgres://x/y");
        let off = parse(&["--fixture-mode", "false"], &[]).unwrap();
        assert!(!off.config.fixture_mode);
        assert_eq!(
            parse(&[], &[]).unwrap().config.database_url,
            "sqlite://tieba_prime.db"
        );
        assert!(parse(&["--nope"], &[]).is_err());
        assert!(parse(&["--port"], &[]).is_err());
        assert!(parse(&["--include-patrol"], &[]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn data_dir_sets_default_database_only() {
        let o = parse(&["--run-due-once", "--data-dir", "/d x"], &[]).unwrap();
        assert!(o.run_due_once);
        assert_eq!(o.config.database_url, "sqlite:///d x/tieba-prime.db?mode=rwc");
        for args in [
            &["--data-dir", "/d", "--db", "/other/a.db"][..],
            &["--database-url", "/other/a.db", "--data-dir", "/d"][..],
        ] {
            assert_eq!(parse(args, &[]).unwrap().config.database_url, "/other/a.db");
        }
        // 保留字符编码后仍指向同一个文件
        let odd = parse(&["--data-dir", "/a%20b?c"], &[]).unwrap();
        assert_eq!(
            sqlite_file_path(&odd.config.database_url),
            Some(PathBuf::from("/a%20b?c/tieba-prime.db"))
        );
    }

    #[test]
    fn master_key_follows_env_then_file_and_never_guesses() {
        let dir = temp_dir();
        let d = dir.to_str().unwrap().to_string();
        let file_key = "k".repeat(40);

        // 定时唤醒：缺失或无效都必须停止，不生成也不使用默认密钥
        let mut o = parse(&["--run-due-once", "--data-dir", &d], &[]).unwrap();
        assert!(resolve_master_key(&mut o).is_err());
        assert!(!dir.join(MASTER_KEY_FILE).exists());
        std::fs::write(dir.join(MASTER_KEY_FILE), "short").unwrap();
        assert!(resolve_master_key(&mut o).is_err());

        std::fs::write(dir.join(MASTER_KEY_FILE), format!("{file_key}\n")).unwrap();
        resolve_master_key(&mut o).unwrap();
        assert_eq!(o.config.master_key, file_key);

        let mut o = parse(
            &["--data-dir", &d],
            &[("TIEBA_PRIME_MASTER_KEY", "from-env")],
        )
        .unwrap();
        resolve_master_key(&mut o).unwrap();
        assert_eq!(o.config.master_key, "from-env");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn normal_start_creates_key_only_for_fresh_data() {
        let dir = temp_dir();
        let d = dir.to_str().unwrap().to_string();
        let mut o = parse(&["--data-dir", &d], &[]).unwrap();
        resolve_master_key(&mut o).unwrap();
        assert_eq!(o.config.master_key.len(), 64);
        assert_eq!(
            std::fs::read_to_string(dir.join(MASTER_KEY_FILE)).unwrap(),
            o.config.master_key
        );
        // 已有数据但密钥丢失：不得换新密钥
        std::fs::remove_file(dir.join(MASTER_KEY_FILE)).unwrap();
        std::fs::write(dir.join(DATABASE_FILE), "x").unwrap();
        let mut o = parse(&["--data-dir", &d], &[]).unwrap();
        assert!(resolve_master_key(&mut o).is_err());
        assert!(!dir.join(MASTER_KEY_FILE).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn browser_open_flags_and_no_open_env_parse_correctly() {
        let base = parse(&[], &[]).unwrap();
        assert!(!base.open_browser && !base.no_open_browser);
        assert_eq!(base.config.port, DEFAULT_PORT);

        let opened = parse(&["--open"], &[]).unwrap();
        assert!(opened.open_browser && !opened.no_open_browser);

        let disabled = parse(&["--no-open"], &[]).unwrap();
        assert!(!disabled.open_browser && disabled.no_open_browser);

        let env_disabled = parse(&[], &[("TIEBA_PRIME_NO_OPEN", "1")]).unwrap();
        assert!(env_disabled.no_open_browser);

        let env_false = parse(&[], &[("TIEBA_PRIME_NO_OPEN", "0")]).unwrap();
        assert!(!env_false.no_open_browser);

        assert!(parse(&["--open=true"], &[]).is_err());
        assert!(parse(&["--no-open=true"], &[]).is_err());
    }

    #[test]
    fn should_auto_open_browser_guards_sidecar_ci_and_headless() {
        let env_fn = |pairs: &[(&str, &str)]| {
            let map: std::collections::HashMap<String, String> = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            move |k: &str| map.get(k).cloned()
        };

        // 默认无 embed-web 不自动打开
        let plain = parse(&["--port", "18765"], &[]).unwrap();
        assert!(!should_auto_open_browser_with_platform(
            &plain,
            &env_fn(&[("DISPLAY", ":0")]),
            false,
            true
        ));

        // 显式 --open 在非 CI / 无 token 下强制打开；显式 --no-open 或 TIEBA_PRIME_NO_OPEN=1 永远优先关闭
        let forced = parse(&["--open", "--port", "0"], &[]).unwrap();
        assert!(should_auto_open_browser_with_platform(
            &forced,
            &env_fn(&[]),
            false,
            true
        ));
        let conflict = parse(&["--open", "--no-open"], &[]).unwrap();
        assert!(!should_auto_open_browser_with_platform(
            &conflict,
            &env_fn(&[("DISPLAY", ":0")]),
            true,
            true
        ));
        assert!(!should_auto_open_browser_with_platform(
            &forced,
            &env_fn(&[("TIEBA_PRIME_NO_OPEN", "1")]),
            true,
            true
        ));

        // embed-web + loopback + 非零端口 + 无 token + 有桌面环境 → 自动打开
        assert!(should_auto_open_browser_with_platform(
            &plain,
            &env_fn(&[("DISPLAY", ":0")]),
            true,
            true
        ));
        assert!(should_auto_open_browser_with_platform(
            &plain,
            &env_fn(&[("WAYLAND_DISPLAY", "wayland-0")]),
            true,
            true
        ));
        assert!(should_auto_open_browser_with_platform(
            &plain,
            &env_fn(&[]),
            true,
            false
        ));

        // 桌面 sidecar（--port 0 / --local-token / TIEBA_PRIME_API_TOKEN / desktop_local）绝不误弹
        let zero_port = parse(&["--port", "0"], &[]).unwrap();
        assert!(!should_auto_open_browser_with_platform(
            &zero_port,
            &env_fn(&[("DISPLAY", ":0")]),
            true,
            true
        ));
        let with_local_token = parse(&["--port", "18765", "--local-token", "secret"], &[]).unwrap();
        assert!(!should_auto_open_browser_with_platform(
            &with_local_token,
            &env_fn(&[("DISPLAY", ":0")]),
            true,
            true
        ));
        let sidecar_mode = parse(&["--port", "18765", "--mode", "desktop_local"], &[]).unwrap();
        assert!(!should_auto_open_browser_with_platform(
            &sidecar_mode,
            &env_fn(&[("DISPLAY", ":0")]),
            true,
            true
        ));
        assert!(!should_auto_open_browser_with_platform(
            &plain,
            &env_fn(&[("DISPLAY", ":0"), ("TIEBA_PRIME_API_TOKEN", "abc")]),
            true,
            true
        ));
        assert!(!should_auto_open_browser_with_platform(
            &plain,
            &env_fn(&[("DISPLAY", ":0"), ("TIEBA_PRIME_LOCAL_TOKEN", "abc")]),
            true,
            true
        ));

        // 非 loopback、CI 或无头 Linux 绝不误弹
        let bind_all = parse(&["--host", "0.0.0.0", "--port", "18765"], &[]).unwrap();
        assert!(!should_auto_open_browser_with_platform(
            &bind_all,
            &env_fn(&[("DISPLAY", ":0")]),
            true,
            true
        ));
        assert!(!should_auto_open_browser_with_platform(
            &plain,
            &env_fn(&[("DISPLAY", ":0"), ("CI", "true")]),
            true,
            true
        ));
        assert!(!should_auto_open_browser_with_platform(
            &plain,
            &env_fn(&[]),
            true,
            true
        ));
    }
}
