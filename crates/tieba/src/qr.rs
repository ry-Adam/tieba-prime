//! 每个二维码独立持有登录会话，确认后仅交付一次凭据。
use crate::{
    client::{bytes, http},
    gateway::*,
    parse::{num, string},
};
use chrono::Utc;
use reqwest::{
    Client, RequestBuilder, Response,
    cookie::{CookieStore, Jar},
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::Write,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tieba_prime_domain::{QrLoginSession, QrLoginStatus as Status};
use tokio::sync::Mutex;

const PASS: &str = "https://passport.baidu.com";
const PASS_HOST: &str = "passport.baidu.com";
const TIEBA: &str = "https://tieba.baidu.com";
const TIEBA_HOST: &str = "tieba.baidu.com";
const TRACE_ENV: &str = "TIEBA_PRIME_TRACE_LOGIN_PATH";
const POLL_TIMEOUT: Duration = Duration::from_secs(15);
const SESSION_TTL: Duration = Duration::from_secs(180);

const MAX_SESSIONS: usize = 64;

struct Pending {
    client: Client,
    jar: Arc<Jar>,
    created: Instant,
    last_polled: Instant,
    gid: String,
    session: QrLoginSession,
}

fn parse_qr_status(payload: &Value) -> Result<i64> {
    match payload.get("status") {
        Some(Value::Number(n)) => n.as_i64().ok_or(TiebaError::Protocol("扫码状态")),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err(TiebaError::Protocol("扫码状态"));
            }
            trimmed
                .parse::<i64>()
                .map_err(|_| TiebaError::Protocol("扫码状态"))
        }
        _ => Err(TiebaError::Protocol("扫码状态")),
    }
}

fn insert_session(
    map: &mut HashMap<String, Arc<Mutex<Pending>>>,
    sign: String,
    pending: Pending,
) -> Result<()> {
    map.retain(|_, p| {
        p.try_lock()
            .map_or(true, |p| p.created.elapsed() < SESSION_TTL)
    });
    if map.len() >= MAX_SESSIONS {
        let victim = map
            .iter()
            .filter_map(|(k, p)| {
                let guard = p.try_lock().ok()?;
                (guard.session.status == Status::Pending).then_some((k.clone(), guard.last_polled))
            })
            .min_by_key(|(_, polled)| *polled)
            .map(|(k, _)| k);
        if let Some(key) = victim {
            map.remove(&key);
        } else {
            return Err(TiebaError::Invalid("正在等待扫码的账号过多"));
        }
    }
    map.insert(sign, Arc::new(Mutex::new(pending)));
    Ok(())
}

#[derive(Default)]
pub struct Sessions(Mutex<HashMap<String, Arc<Mutex<Pending>>>>);

#[derive(Debug, Serialize)]
struct LoginTraceEntry<'a> {
    ts: String,
    step: &'a str,
    host: &'a str,
    path: &'a str,
    http_status: Option<u16>,
    status: &'a str,
    has_bduss: bool,
    has_stoken: bool,
    latency_ms: u64,
}

fn trace_status(status: Status) -> &'static str {
    match status {
        Status::Pending => "pending",
        Status::Scanned => "scanned",
        Status::Confirmed => "confirmed",
        Status::Expired => "expired",
        Status::Failed => "failed",
    }
}

fn status_message(status: Status) -> &'static str {
    match status {
        Status::Pending => "请使用百度或百度贴吧 App 扫一扫",
        Status::Scanned => "扫描成功，请在手机上点击确认",
        Status::Confirmed => "登录成功",
        Status::Expired => "二维码已过期，请刷新重试",
        Status::Failed => "扫码登录失败，请刷新重试",
    }
}

fn append_trace_line(path: &Path, entry: &LoginTraceEntry<'_>) {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    let Ok(line) = serde_json::to_string(entry) else {
        return;
    };
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{line}");
    }
}

fn record_trace(entry: LoginTraceEntry<'_>) {
    let Ok(raw) = std::env::var(TRACE_ENV) else {
        return;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return;
    }
    append_trace_line(Path::new(trimmed), &entry);
}

fn jsonp(data: &[u8]) -> Result<Value> {
    let s = std::str::from_utf8(data)
        .map_err(|_| TiebaError::Protocol("扫码信息"))?
        .trim()
        .trim_end_matches(';');
    let body = s
        .strip_prefix("tbprime(")
        .and_then(|v| v.strip_suffix(')'))
        .unwrap_or(s);
    serde_json::from_str(body).map_err(|_| TiebaError::Protocol("扫码信息"))
}

fn is_baidu_https_url(parsed: &url::Url) -> bool {
    parsed.scheme() == "https"
        && parsed.username().is_empty()
        && parsed.password().is_none()
        && parsed
            .host_str()
            .is_some_and(|h| h == "baidu.com" || h.ends_with(".baidu.com"))
}

fn baidu_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 5 || !is_baidu_https_url(attempt.url()) {
            return attempt.stop();
        }
        attempt.follow()
    })
}

fn is_allowed_qr_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "passport.baidu.com"
            | "wappass.baidu.com"
            | "tieba.baidu.com"
            | "tiebac.baidu.com"
            | "tb.baidu.com"
            | "im.baidu.com"
            | "qr.baidu.com"
    )
}

fn validate_qr_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TiebaError::Protocol("二维码"));
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if lower.starts_with("https://") {
        &trimmed["https://".len()..]
    } else if lower.starts_with("http://") {
        &trimmed["http://".len()..]
    } else if let Some(after_slashes) = trimmed.strip_prefix("//") {
        after_slashes
    } else {
        trimmed
    };
    if rest.is_empty() || rest.starts_with('/') {
        return Err(TiebaError::Protocol("二维码"));
    }
    let qr_url = format!("https://{rest}");
    let parsed = url::Url::parse(&qr_url).map_err(|_| TiebaError::Protocol("二维码"))?;
    let host_ok = parsed.host_str().is_some_and(is_allowed_qr_host);
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || !host_ok
    {
        return Err(TiebaError::Protocol("二维码"));
    }
    Ok(qr_url)
}

fn parse_cookie_header(raw: &str) -> HashMap<String, String> {
    let mut cookies = HashMap::new();
    for part in raw.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let value = v.trim();
        if !key.is_empty() && !value.is_empty() {
            cookies.entry(key.to_string()).or_insert_with(|| value.to_string());
        }
    }
    cookies
}

fn cookies_for_url(jar: &Jar, raw_url: &str) -> HashMap<String, String> {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return HashMap::new();
    };
    let Some(header) = jar.cookies(&parsed) else {
        return HashMap::new();
    };
    let Ok(s) = header.to_str() else {
        return HashMap::new();
    };
    parse_cookie_header(s)
}

/// 从会话 Cookie 罐中提取 (BDUSS/BDUSS_BFESS, STOKEN, 是否已取得 tieba.baidu.com 作用域的 STOKEN)。
fn extract_credentials_from_jar(jar: &Jar) -> (Option<String>, Option<String>, bool) {
    let tieba = cookies_for_url(jar, &format!("{TIEBA}/"));
    let passport = cookies_for_url(jar, &format!("{PASS}/"));

    let bduss = tieba
        .get("BDUSS")
        .or_else(|| passport.get("BDUSS"))
        .or_else(|| tieba.get("BDUSS_BFESS"))
        .or_else(|| passport.get("BDUSS_BFESS"))
        .cloned();

    let tieba_stoken = tieba.get("STOKEN").cloned();
    let has_tieba_stoken = tieba_stoken.is_some();
    // 严格隔离 STOKEN 作用域：绝不把 passport.baidu.com 的 STOKEN 误当 tieba.baidu.com 的 STOKEN 存库，
    // 否则后续 /c/c/post/add 携带错域 stoken 会触发 error_code = 1。
    let stoken = tieba_stoken;

    (bduss, stoken, has_tieba_stoken)
}

fn request(c: &Client, gid: &str, path: &str) -> RequestBuilder {
    let now = Utc::now().timestamp_millis().to_string();
    c.get(format!("{PASS}{path}")).query(&[
        ("tpl", "tb"),
        ("apiver", "v3"),
        ("gid", gid),
        ("callback", "tbprime"),
        ("tt", &now),
        ("_", &now),
    ])
}

async fn send_raw(req: RequestBuilder) -> (Option<u16>, Result<Response>) {
    match req.send().await {
        Ok(res) => {
            let code = res.status().as_u16();
            (Some(code), Ok(res))
        }
        Err(e) => (
            None,
            Err(TiebaError::Network(if e.is_timeout() {
                "连接超时"
            } else {
                "请检查网络连接"
            })),
        ),
    }
}

async fn exchange_tieba_stoken(client: &Client, jar: &Jar) {
    let index_path = "/index.html";
    let start = Instant::now();
    let (http_status, res) = send_raw(client.get(format!("{TIEBA}{index_path}"))).await;
    drop(res);
    let (bduss, stoken, has_tieba_stoken) = extract_credentials_from_jar(jar);
    record_trace(LoginTraceEntry {
        ts: Utc::now().to_rfc3339(),
        step: "stoken_exchange",
        host: TIEBA_HOST,
        path: index_path,
        http_status,
        status: if http_status.is_some() { "ok" } else { "error" },
        has_bduss: bduss.is_some(),
        has_stoken: stoken.is_some(),
        latency_ms: start.elapsed().as_millis() as u64,
    });

    if !has_tieba_stoken {
        let tbs_path = "/dc/common/tbs";
        let start = Instant::now();
        let (http_status, res) = send_raw(client.get(format!("{TIEBA}{tbs_path}"))).await;
        drop(res);
        let (bduss, stoken, _) = extract_credentials_from_jar(jar);
        record_trace(LoginTraceEntry {
            ts: Utc::now().to_rfc3339(),
            step: "stoken_exchange",
            host: TIEBA_HOST,
            path: tbs_path,
            http_status,
            status: if http_status.is_some() { "ok" } else { "error" },
            has_bduss: bduss.is_some(),
            has_stoken: stoken.is_some(),
            latency_ms: start.elapsed().as_millis() as u64,
        });
    }
}

impl Sessions {
    pub async fn start(&self) -> Result<QrLoginSession> {
        let jar = Arc::new(Jar::default());
        let client = http()
            .cookie_provider(jar.clone())
            .redirect(baidu_redirect_policy())
            .build()
            .map_err(|_| TiebaError::Network("无法初始化扫码登录"))?;
        let gid = uuid::Uuid::new_v4().to_string().to_uppercase();
        let path = "/v2/api/getqrcode";
        let req = request(&client, &gid, path).query(&[("lp", "pc"), ("qrloginfrom", "pc")]);
        let start = Instant::now();
        let (http_status, sent) = send_raw(req).await;
        let res = match sent {
            Ok(res) if res.status().is_success() => res,
            Ok(res) => {
                let code = res.status().as_u16();
                record_trace(LoginTraceEntry {
                    ts: Utc::now().to_rfc3339(),
                    step: "qr_start",
                    host: PASS_HOST,
                    path,
                    http_status: Some(code),
                    status: "error",
                    has_bduss: false,
                    has_stoken: false,
                    latency_ms: start.elapsed().as_millis() as u64,
                });
                return Err(TiebaError::remote(code.into()));
            }
            Err(e) => {
                record_trace(LoginTraceEntry {
                    ts: Utc::now().to_rfc3339(),
                    step: "qr_start",
                    host: PASS_HOST,
                    path,
                    http_status,
                    status: "error",
                    has_bduss: false,
                    has_stoken: false,
                    latency_ms: start.elapsed().as_millis() as u64,
                });
                return Err(e);
            }
        };
        let v = jsonp(&bytes(res).await?)?;
        let sign = string(&v["sign"]);
        let qr_url = validate_qr_url(&string(&v["imgurl"]))?;
        if sign.is_empty() {
            record_trace(LoginTraceEntry {
                ts: Utc::now().to_rfc3339(),
                step: "qr_start",
                host: PASS_HOST,
                path,
                http_status,
                status: "failed",
                has_bduss: false,
                has_stoken: false,
                latency_ms: start.elapsed().as_millis() as u64,
            });
            return Err(TiebaError::Protocol("二维码"));
        }
        let session = QrLoginSession {
            sign: sign.clone(),
            qr_url,
            status: Status::Pending,
            message: Some(status_message(Status::Pending).into()),
            account: None,
        };
        let now = Instant::now();
        let mut map = self.0.lock().await;
        insert_session(
            &mut map,
            sign,
            Pending {
                client,
                jar,
                created: now,
                last_polled: now,
                gid,
                session: session.clone(),
            },
        )?;
        record_trace(LoginTraceEntry {
            ts: Utc::now().to_rfc3339(),
            step: "qr_start",
            host: PASS_HOST,
            path,
            http_status,
            status: trace_status(Status::Pending),
            has_bduss: false,
            has_stoken: false,
            latency_ms: start.elapsed().as_millis() as u64,
        });
        Ok(session)
    }

    pub async fn poll(&self, sign: &str) -> Result<QrLoginPoll> {
        let entry = self
            .0
            .lock()
            .await
            .get(sign)
            .cloned()
            .ok_or(TiebaError::NotFound("扫码会话"))?;
        let mut state = entry
            .try_lock()
            .map_err(|_| TiebaError::Network("正在查询扫码状态，请稍后重试"))?;
        state.last_polled = Instant::now();
        let mut credentials = None;
        let mut custom_message: Option<String> = None;
        let poll_path = "/channel/unicast";

        let status = if state.created.elapsed() >= SESSION_TTL {
            record_trace(LoginTraceEntry {
                ts: Utc::now().to_rfc3339(),
                step: "qr_poll",
                host: PASS_HOST,
                path: poll_path,
                http_status: None,
                status: trace_status(Status::Expired),
                has_bduss: false,
                has_stoken: false,
                latency_ms: 0,
            });
            Status::Expired
        } else {
            let req = request(&state.client, &state.gid, poll_path)
                .query(&[("channel_id", sign)])
                .timeout(POLL_TIMEOUT);
            let start = Instant::now();
            let (http_status, sent) = send_raw(req).await;
            let poll_latency = start.elapsed().as_millis() as u64;
            let v = match sent {
                Ok(res) if res.status().is_success() => jsonp(&bytes(res).await?)?,
                Ok(res) => {
                    let code = res.status().as_u16();
                    record_trace(LoginTraceEntry {
                        ts: Utc::now().to_rfc3339(),
                        step: "qr_poll",
                        host: PASS_HOST,
                        path: poll_path,
                        http_status: Some(code),
                        status: "error",
                        has_bduss: false,
                        has_stoken: false,
                        latency_ms: poll_latency,
                    });
                    return Err(TiebaError::remote(code.into()));
                }
                // 长轮询超时属于正常等待，保持当前状态让前端继续轮询，不终止会话。
                Err(TiebaError::Network("连接超时")) => {
                    state.session.message = Some(status_message(state.session.status).into());
                    record_trace(LoginTraceEntry {
                        ts: Utc::now().to_rfc3339(),
                        step: "qr_poll",
                        host: PASS_HOST,
                        path: poll_path,
                        http_status,
                        status: "timeout",
                        has_bduss: false,
                        has_stoken: false,
                        latency_ms: poll_latency,
                    });
                    return Ok(QrLoginPoll {
                        session: state.session.clone(),
                        credentials: None,
                    });
                }
                Err(e) => {
                    record_trace(LoginTraceEntry {
                        ts: Utc::now().to_rfc3339(),
                        step: "qr_poll",
                        host: PASS_HOST,
                        path: poll_path,
                        http_status,
                        status: "error",
                        has_bduss: false,
                        has_stoken: false,
                        latency_ms: poll_latency,
                    });
                    return Err(e);
                }
            };
            let payload = match v["channel_v"].as_str() {
                Some(s) => serde_json::from_str(s).map_err(|_| TiebaError::Protocol("扫码结果"))?,
                None => v["channel_v"].clone(),
            };
            let errno = num(&v["errno"]);
            let next = if errno == 0 {
                match parse_qr_status(&payload)? {
                    0 if !string(&payload["v"]).is_empty() => {
                    record_trace(LoginTraceEntry {
                        ts: Utc::now().to_rfc3339(),
                        step: "qr_poll",
                        host: PASS_HOST,
                        path: poll_path,
                        http_status,
                        status: "confirming",
                        has_bduss: false,
                        has_stoken: false,
                        latency_ms: poll_latency,
                    });

                    let login_path = "/v3/login/main/qrbdusslogin";
                    let req = request(&state.client, &state.gid, login_path).query(&[
                        ("bduss", string(&payload["v"])),
                        ("alg", "v3".into()),
                        ("loginVersion", "v4".into()),
                        ("qrcode", "1".into()),
                        ("time", Utc::now().timestamp().to_string()),
                        ("u", format!("{TIEBA}/")),
                    ]);
                    let login_start = Instant::now();
                    let (login_status, login_res) = send_raw(req).await;
                    let login_latency = login_start.elapsed().as_millis() as u64;
                    let (init_bduss, init_stoken, _) = extract_credentials_from_jar(&state.jar);
                    record_trace(LoginTraceEntry {
                        ts: Utc::now().to_rfc3339(),
                        step: "qrbdusslogin",
                        host: PASS_HOST,
                        path: login_path,
                        http_status: login_status,
                        status: if login_res.is_ok() { "ok" } else { "error" },
                        has_bduss: init_bduss.is_some(),
                        has_stoken: init_stoken.is_some(),
                        latency_ms: login_latency,
                    });
                    if let Err(e) = login_res
                        && init_bduss.is_none()
                    {
                        return Err(e);
                    }

                    // 补一次贴吧首页（及必要时 tbs）请求，确保拿到 tieba.baidu.com 作用域的 STOKEN。
                    exchange_tieba_stoken(&state.client, &state.jar).await;

                    let (bduss, stoken, _) = extract_credentials_from_jar(&state.jar);
                    if let Some(bduss) = bduss {
                        credentials = Some(LoginCredentials { bduss, stoken });
                        Status::Confirmed
                    } else {
                        custom_message = Some("未能获取登录凭据，请重新扫码".into());
                        Status::Failed
                    }
                    }
                    1 => Status::Scanned,
                    _ => Status::Failed,
                }
            } else if errno == 1 {
                state.session.status
            } else if errno == 2 {
                Status::Expired
            } else {
                Status::Failed
            };
            if next != Status::Confirmed && next != Status::Failed {
                record_trace(LoginTraceEntry {
                    ts: Utc::now().to_rfc3339(),
                    step: "qr_poll",
                    host: PASS_HOST,
                    path: poll_path,
                    http_status,
                    status: trace_status(next),
                    has_bduss: false,
                    has_stoken: false,
                    latency_ms: poll_latency,
                });
            }
            next
        };

        state.session.status = status;
        state.session.message = Some(
            custom_message.unwrap_or_else(|| status_message(status).into()),
        );
        if !matches!(status, Status::Pending | Status::Scanned) {
            self.0.lock().await.remove(sign);
        }
        Ok(QrLoginPoll {
            session: state.session.clone(),
            credentials,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_parse_expected_callback() {
        assert_eq!(
            jsonp(br#"tbprime({"errno":0,"sign":"demo"});"#).unwrap()["sign"],
            "demo"
        );
        assert_eq!(jsonp(br#"{"errno":2}"#).unwrap()["errno"], 2);
        assert!(jsonp(br#"other({"errno":0});"#).is_err());
    }

    #[test]
    fn poll_timeout_fits_under_web_default_timeout() {
        assert!(POLL_TIMEOUT < Duration::from_secs(30));
    }

    #[test]
    fn validate_qr_url_enforces_https_and_baidu_domain() {
        assert_eq!(
            validate_qr_url("passport.baidu.com/v2/api/qrcode?sign=1").unwrap(),
            "https://passport.baidu.com/v2/api/qrcode?sign=1"
        );
        assert_eq!(
            validate_qr_url("http://passport.baidu.com/qr").unwrap(),
            "https://passport.baidu.com/qr"
        );
        for bad in [
            "",
            "https://evil.example.org/qr",
            "https://user:pass@passport.baidu.com/qr",
            "https://evil-baidu.com/qr",
        ] {
            assert!(validate_qr_url(bad).is_err(), "expected err for {bad}");
        }
    }

    #[test]
    fn extract_credentials_prefers_tieba_stoken_and_falls_back_to_bfess() {
        let jar = Jar::default();
        let pass_url = url::Url::parse("https://passport.baidu.com/").unwrap();
        let tieba_url = url::Url::parse("https://tieba.baidu.com/").unwrap();

        jar.add_cookie_str(
            "BDUSS_BFESS=bfess-secret; Domain=.baidu.com; Path=/; Secure",
            &pass_url,
        );
        jar.add_cookie_str(
            "STOKEN=passport-stoken; Domain=passport.baidu.com; Path=/; Secure",
            &pass_url,
        );

        let (bduss, stoken, has_tieba_stoken) = extract_credentials_from_jar(&jar);
        assert_eq!(bduss.as_deref(), Some("bfess-secret"));
        assert!(stoken.is_none());
        assert!(!has_tieba_stoken);

        jar.add_cookie_str(
            "BDUSS=primary-bduss; Domain=.baidu.com; Path=/; Secure",
            &tieba_url,
        );
        jar.add_cookie_str(
            "STOKEN=tieba-stoken; Domain=tieba.baidu.com; Path=/; Secure",
            &tieba_url,
        );

        let (bduss, stoken, has_tieba_stoken) = extract_credentials_from_jar(&jar);
        assert_eq!(bduss.as_deref(), Some("primary-bduss"));
        assert_eq!(stoken.as_deref(), Some("tieba-stoken"));
        assert!(has_tieba_stoken);
    }

    #[test]
    fn trace_output_contains_only_sanitized_fields_and_zero_secrets() {
        let raw_bduss = "SECRET_BDUSS_VALUE_987654321";
        let raw_stoken = "SECRET_STOKEN_VALUE_123456789";
        let raw_sign = "SECRET_SIGN_TOKEN_ABCDEF";

        let entry = LoginTraceEntry {
            ts: "2026-12-28T20:00:00Z".into(),
            step: "stoken_exchange",
            host: TIEBA_HOST,
            path: "/index.html",
            http_status: Some(200),
            status: "ok",
            has_bduss: true,
            has_stoken: true,
            latency_ms: 42,
        };

        let serialized = serde_json::to_string(&entry).unwrap();
        let parsed: Value = serde_json::from_str(&serialized).unwrap();
        let obj = parsed.as_object().unwrap();

        assert_eq!(obj.len(), 9);
        for key in [
            "ts",
            "step",
            "host",
            "path",
            "http_status",
            "status",
            "has_bduss",
            "has_stoken",
            "latency_ms",
        ] {
            assert!(obj.contains_key(key), "missing key {key}");
        }
        assert_eq!(parsed["has_bduss"], true);
        assert_eq!(parsed["has_stoken"], true);
        assert!(!serialized.contains(raw_bduss));
        assert!(!serialized.contains(raw_stoken));
        assert!(!serialized.contains(raw_sign));

        let temp_path = std::env::temp_dir().join(format!(
            "tieba-prime-qr-trace-test-{}.jsonl",
            uuid::Uuid::new_v4()
        ));
        append_trace_line(&temp_path, &entry);
        let written = std::fs::read_to_string(&temp_path).unwrap();
        let _ = std::fs::remove_file(&temp_path);
        assert_eq!(written.trim(), serialized);
    }

    #[test]
    fn status_messages_are_user_friendly() {
        assert_eq!(
            status_message(Status::Pending),
            "请使用百度或百度贴吧 App 扫一扫"
        );
        assert_eq!(
            status_message(Status::Scanned),
            "扫描成功，请在手机上点击确认"
        );
        assert_eq!(status_message(Status::Confirmed), "登录成功");
        assert_eq!(
            status_message(Status::Expired),
            "二维码已过期，请刷新重试"
        );
    }

    #[test]
    fn parse_qr_status_rejects_missing_null_and_non_integer_values() {
        for bad in [
            serde_json::json!({}),
            serde_json::json!({ "status": null }),
            serde_json::json!({ "status": "" }),
            serde_json::json!({ "status": "abc" }),
            serde_json::json!({ "status": true }),
            serde_json::json!({ "status": 1.5 }),
            serde_json::json!({ "status": [] }),
            serde_json::json!({ "status": {} }),
            serde_json::json!(null),
        ] {
            assert!(
                matches!(parse_qr_status(&bad), Err(TiebaError::Protocol(_))),
                "payload {bad} must fail strict status parsing"
            );
        }
        assert_eq!(parse_qr_status(&serde_json::json!({ "status": 0 })).unwrap(), 0);
        assert_eq!(parse_qr_status(&serde_json::json!({ "status": 1 })).unwrap(), 1);
        assert_eq!(parse_qr_status(&serde_json::json!({ "status": "0" })).unwrap(), 0);
        assert_eq!(parse_qr_status(&serde_json::json!({ "status": "1" })).unwrap(), 1);
    }

    fn dummy_pending(sign: &str, status: Status, age_secs: u64) -> Pending {
        let now = Instant::now();
        let polled = now
            .checked_sub(Duration::from_secs(age_secs))
            .unwrap_or(now);
        Pending {
            client: Client::new(),
            jar: Arc::new(Jar::default()),
            created: now,
            last_polled: polled,
            gid: "g".into(),
            session: QrLoginSession {
                sign: sign.into(),
                qr_url: "https://passport.baidu.com/v2/api/qrcode".into(),
                status,
                message: None,
                account: None,
            },
        }
    }

    #[test]
    fn insert_session_evicts_oldest_pending_and_rejects_when_all_scanned() {
        let mut map = HashMap::new();
        for i in 0..MAX_SESSIONS {
            let sign = format!("s{i}");
            let age = if i == 7 { 500 } else { (MAX_SESSIONS - i) as u64 };
            insert_session(&mut map, sign.clone(), dummy_pending(&sign, Status::Pending, age))
                .unwrap();
        }
        assert_eq!(map.len(), MAX_SESSIONS);
        // 第 65 个会话应淘汰最久未轮询的 Pending 会话（s7）
        insert_session(&mut map, "new".into(), dummy_pending("new", Status::Pending, 0)).unwrap();
        assert_eq!(map.len(), MAX_SESSIONS);
        assert!(!map.contains_key("s7"));
        assert!(map.contains_key("new"));

        // 全部为 Scanned（活跃中）时应拒绝新会话
        let mut active_map = HashMap::new();
        for i in 0..MAX_SESSIONS {
            let sign = format!("a{i}");
            insert_session(
                &mut active_map,
                sign.clone(),
                dummy_pending(&sign, Status::Scanned, i as u64),
            )
            .unwrap();
        }
        let err = insert_session(
            &mut active_map,
            "overflow".into(),
            dummy_pending("overflow", Status::Pending, 0),
        )
        .unwrap_err();
        assert!(matches!(err, TiebaError::Invalid(_)));
    }

    #[test]
    fn validate_qr_url_allows_only_official_hosts_and_strips_single_scheme() {
        assert_eq!(
            validate_qr_url("http://passport.baidu.com/v2/api/qrcode?sign=1").unwrap(),
            "https://passport.baidu.com/v2/api/qrcode?sign=1"
        );
        assert_eq!(
            validate_qr_url("//wappass.baidu.com/qrcode/img").unwrap(),
            "https://wappass.baidu.com/qrcode/img"
        );
        assert!(validate_qr_url("https://evil.baidu.com/v2/api/qrcode").is_err());
        assert!(validate_qr_url("https://http://passport.baidu.com/qrcode").is_err());
        assert!(validate_qr_url("https://passport.baidu.com.evil.example/qr").is_err());
    }
}
