//! 贴吧 Prime 独立服务端二进制入口（支持 CLI 参数与 `TIEBA_PRIME_*` 环境变量）

use std::io::Write;
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

use anyhow::Result;
use tieba_prime::cli::{self, CliOptions};
use tieba_prime::due_runner::{self, DueRunOptions, DueRunReport};
use tieba_prime::start_server;
use tokio::sync::watch;
use tracing_subscriber::{EnvFilter, fmt};

fn env_opt(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|s| !s.is_empty())
}

/// 等待退出信号：Ctrl+C，以及 `docker stop`、系统服务发出的终止信号
async fn wait_for_exit_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
                return;
            }
            Err(err) => tracing::warn!("无法监听终止信号：{err}"),
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn init_logging(to_stderr: bool) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    if to_stderr {
        // 标准输出只留给那一行结果
        fmt()
            .with_env_filter(filter)
            .with_ansi(false)
            .with_writer(std::io::stderr)
            .init();
    } else {
        fmt().with_env_filter(filter).init();
    }
}

fn print_report(report: DueRunReport) -> ExitCode {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", report.summary);
    let _ = out.flush();
    ExitCode::from(u8::try_from(report.exit_code).unwrap_or(1))
}

async fn run_due_once(mut opts: CliOptions) -> DueRunReport {
    // 白名单检查先于一切：不完整时不读密钥、不开数据库、不联网
    if let Err(err) = tieba_prime::test_guard_preflight() {
        return DueRunReport::failed(due_runner::EXIT_GUARD_REFUSED, "test_guard_refused", &err);
    }
    if opts.data_dir.as_ref().is_some_and(|d| !d.is_dir()) {
        return DueRunReport::failed(
            due_runner::EXIT_UNAVAILABLE,
            "data_dir_unavailable",
            "数据目录不存在或无法访问",
        );
    }
    if let Err(err) = cli::resolve_master_key(&mut opts) {
        return DueRunReport::failed(
            due_runner::EXIT_UNAVAILABLE,
            "key_unavailable",
            &err.to_string(),
        );
    }

    let (stop_tx, stop) = watch::channel(false);
    let signal_task = tokio::spawn(async move {
        wait_for_exit_signal().await;
        let _ = stop_tx.send(true);
        // 保持发送端存活，直到主流程写完结果
        std::future::pending::<()>().await;
    });
    // 放进子任务：内部崩溃也要给出一行结果，而不是只有堆栈
    let report = tokio::spawn(due_runner::run_due_once(DueRunOptions {
        config: opts.config,
        data_dir: opts.data_dir,
        include_patrol: opts.include_patrol,
        stop,
    }))
    .await
    .unwrap_or_else(|_| {
        DueRunReport::failed(
            due_runner::EXIT_INTERNAL,
            "internal_error",
            "执行时发生内部错误",
        )
    });
    signal_task.abort();
    report
}

fn browser_url_for(host: &str, port: u16) -> String {
    let trimmed = host.trim();
    if trimmed == "::1" || trimmed == "[::1]" {
        format!("http://[::1]:{port}/")
    } else if trimmed == "0.0.0.0" || trimmed == "::" {
        format!("http://127.0.0.1:{port}/")
    } else if trimmed.eq_ignore_ascii_case("localhost") {
        format!("http://localhost:{port}/")
    } else {
        format!("http://{trimmed}:{port}/")
    }
}

fn open_browser(url: &str) {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return;
    }
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", "", url]);
        c
    };
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = Command::new("open");
        c.arg(url);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = Command::new("xdg-open");
        c.arg(url);
        c
    };
    #[cfg(not(any(target_os = "windows", unix)))]
    {
        tracing::info!("请手动在浏览器打开：{url}");
        return;
    }

    #[cfg(any(target_os = "windows", unix))]
    {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        match cmd.spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || {
                    let _ = child.wait();
                });
            }
            Err(err) => {
                tracing::warn!("未能自动打开系统浏览器（{err}），请手动访问：{url}");
            }
        }
    }
}

#[cfg(feature = "embed-web")]
async fn probe_existing_tieba_prime(base_url: &str) -> bool {
    let client = match reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(800))
        .build()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    let health_url = format!("{base_url}api/health");
    let Ok(resp) = client.get(&health_url).send().await else {
        return false;
    };
    if !resp.status().is_success() {
        return false;
    }
    let Ok(body) = resp.json::<serde_json::Value>().await else {
        return false;
    };
    if body.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        return false;
    }
    let Some(data) = body.get("data") else {
        return false;
    };
    let status_ok = data.get("status").and_then(|v| v.as_str()) == Some("ok");
    let name = data
        .get("app_name")
        .or_else(|| data.get("name"))
        .and_then(|v| v.as_str());
    status_ok && name == Some(tieba_prime::state::APP_NAME)
}

#[cfg(feature = "embed-web")]
fn is_addr_in_use(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io_err| io_err.kind() == std::io::ErrorKind::AddrInUse)
    })
}

async fn serve(mut opts: CliOptions) -> Result<()> {
    let allow_insecure =
        env_opt("TIEBA_PRIME_ALLOW_INSECURE_NO_AUTH").is_some_and(|v| cli::parse_bool(&v));
    cli::validate_standalone_config(&opts.config, allow_insecure)?;

    let auto_open = cli::should_auto_open_browser(&opts, &env_opt);
    #[cfg(feature = "embed-web")]
    let can_reuse_existing =
        auto_open && cli::is_loopback_host(&opts.config.host) && opts.config.port != 0;
    #[cfg(feature = "embed-web")]
    let probe_url = browser_url_for(&opts.config.host, opts.config.port);

    #[cfg(feature = "embed-web")]
    if can_reuse_existing && probe_existing_tieba_prime(&probe_url).await {
        println!("检测到贴吧 Prime 已在运行：{probe_url}（已为你打开浏览器）");
        open_browser(&probe_url);
        return Ok(());
    }

    if let Some(dir) = &opts.data_dir {
        std::fs::create_dir_all(dir)?;
        cli::resolve_master_key(&mut opts)?;
    }

    let server = match start_server(opts.config.clone(), opts.data_dir).await {
        Ok(server) => server,
        #[cfg(feature = "embed-web")]
        Err(err) if can_reuse_existing && is_addr_in_use(&err) => {
            if probe_existing_tieba_prime(&probe_url).await {
                println!("检测到贴吧 Prime 已在运行：{probe_url}（已为你打开浏览器）");
                open_browser(&probe_url);
                return Ok(());
            }
            return Err(anyhow::anyhow!(
                "端口 {} 已被其他程序占用，请使用 --port <其他端口> 启动（原始错误：{err:#}）",
                opts.config.port
            ));
        }
        Err(err) => return Err(err),
    };

    let url = browser_url_for(&opts.config.host, server.addr.port());
    if cfg!(feature = "embed-web") {
        println!("贴吧 Prime 轻享版已启动：{url}（按 Ctrl+C 退出）");
    }
    tracing::info!("贴吧 Prime 服务已监听 {url}");
    if auto_open {
        open_browser(&url);
    }

    wait_for_exit_signal().await;
    server.stop(Duration::from_millis(2_500)).await;
    tracing::info!("贴吧 Prime 服务已安全停止");
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // 参数写错时也要按单次执行的约定返回，便于系统计划任务识别
    let wants_due_run = args.iter().any(|a| a.starts_with("--run-due-once"));
    let opts = match cli::parse_args(args, &env_opt) {
        Ok(opts) => opts,
        Err(err) if wants_due_run => {
            return print_report(DueRunReport::failed(
                due_runner::EXIT_USAGE,
                "invalid_arguments",
                &err.to_string(),
            ));
        }
        Err(err) => {
            eprintln!("Error: {err:#}");
            return ExitCode::FAILURE;
        }
    };
    if opts.show_help {
        println!("{}", cli::HELP);
        return ExitCode::SUCCESS;
    }
    init_logging(opts.run_due_once);
    if opts.run_due_once {
        return print_report(run_due_once(opts).await);
    }
    match serve(opts).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Error: {err:#}");
            ExitCode::FAILURE
        }
    }
}
