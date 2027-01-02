use super::*;

pub(super) const APP: &str = "https://tiebac.baidu.com";

pub(super) const WEB: &str = "https://tieba.baidu.com";

pub(super) const VERSION: &str = "22.15.1.0";

pub(super) const LEGACY: &str = "12.64.1.1";

pub(super) const ROUND9_CLIENT_VERSION: &str = "12.52.1.0";

pub(super) const APP_ANDROID_UA: &str = "bdtb for Android 12.52.1.0";

pub(super) const DESKTOP_CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

pub(super) const STOKEN_SYNC_SEED_URL: &str = "https://passport.baidu.com/v3/login/api/auth/?return_type=5&tpl=tb&u=https%3A%2F%2Ftieba.baidu.com%2Fbawu2%2Fplatform%2Findex";

pub(super) const STOKEN_SYNC_FALLBACK_URL: &str = "https://tieba.baidu.com/f/user/json_userinfo";

pub(super) const STOKEN_CACHE_TTL: Duration = Duration::from_secs(1800);

pub(super) const STOKEN_CACHE_MAX: usize = 512;

pub(super) const STOKEN_SYNC_MAX_HOPS: usize = 6;

pub(super) const WEB_SAME_ORIGIN_MAX_HOPS: usize = 3;

/// 单条私信最大字符上限（客户端与服务端路由共用单一真相）。
pub const MAX_PRIVATE_MESSAGE_CHARS: usize = 1000;

pub(super) const PM_MOBILE_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1";

pub(super) fn common(b: &str, version: &str) -> w::Common {
    w::Common {
        client_type: 2,
        client_version: version.into(),
        bduss: b.into(),
    }
}

pub(super) fn page(p: u32) -> Result<i32> {
    i32::try_from(p)
        .ok()
        .filter(|n| *n > 0)
        .ok_or(TiebaError::Invalid("页码无效"))
}

pub(super) fn token(b: &str, s: Option<&str>) -> Result<HeaderValue> {
    if b.is_empty()
        || [b, s.unwrap_or_default()]
            .iter()
            .any(|t| t.bytes().any(|c| !c.is_ascii_graphic() || c == b';'))
    {
        return Err(TiebaError::Invalid("登录凭据无效"));
    }
    let cookie = match s.filter(|t| !t.is_empty()) {
        Some(s) => format!("BDUSS={b}; STOKEN={s}"),
        None => format!("BDUSS={b}"),
    };
    let mut value =
        HeaderValue::from_str(&cookie).map_err(|_| TiebaError::Invalid("登录凭据无效"))?;
    value.set_sensitive(true);
    Ok(value)
}

pub(crate) fn http() -> reqwest::ClientBuilder {
    Client::builder()
        .use_rustls_tls()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(24)
        .pool_idle_timeout(Duration::from_secs(90))
        .tcp_keepalive(Duration::from_secs(30))
        .tcp_nodelay(true)
        .http2_keep_alive_interval(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(12))
        .user_agent(APP_ANDROID_UA)
}

pub(super) fn is_truthy_flag(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => {
            n.as_i64().is_some_and(|i| i != 0)
                || n.as_u64().is_some_and(|u| u != 0)
                || n.as_f64().is_some_and(|f| f != 0.0)
        }
        Value::String(s) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true"),
        _ => false,
    }
}

pub(super) fn response_requires_vcode(code: i64, err_msg: &str, v: &Value) -> bool {
    if matches!(code, 220034 | 2150040) {
        return true;
    }
    if is_truthy_flag(&v["info"]["need_vcode"])
        || is_truthy_flag(&v["data"]["need_vcode"])
        || is_truthy_flag(&v["data"]["vcode"]["need_vcode"])
    {
        return true;
    }
    if code != 0 {
        let lower_msg = err_msg.to_ascii_lowercase();
        if lower_msg.contains("captcha")
            || err_msg.contains("验证码")
            || err_msg.contains("安全验证")
        {
            return true;
        }
        // 贴吧部分业务错误（如 238009「由于楼主设置了评论权限你无法评论此贴哦」）
        // 在 need_vcode="" 时仍会顺手下发 vcode_md5，不能因此吞掉真实业务报错。
        let has_captcha_payload = !string(&v["info"]["vcode_pic_url"]).is_empty()
            || !string(&v["data"]["vcode"]["captcha_vcode_str"]).is_empty()
            || (err_msg.trim().is_empty()
                && (!string(&v["info"]["vcode_md5"]).is_empty()
                    || !string(&v["data"]["vcode_md5"]).is_empty()));
        if has_captcha_payload {
            return true;
        }
    }
    false
}

/// 严格校验百度重定向目标域名白名单（仅允许 HTTPS 且无 userinfo），防止 SSRF 或凭据外泄。
pub(super) fn is_allowed_baidu_redirect_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "tieba.baidu.com" | "passport.baidu.com" | "wappass.baidu.com" | "baidu.com"
    )
}

pub(super) fn resolve_allowed_baidu_redirect(base: &url::Url, location: &str) -> Option<url::Url> {
    let target = base.join(location.trim()).ok()?;
    if target.scheme() != "https" || !target.username().is_empty() || target.password().is_some() {
        return None;
    }
    let host = target.host_str()?;
    is_allowed_baidu_redirect_host(host).then_some(target)
}

/// 从 `Set-Cookie` 响应头集合中大小写不敏感地提取 `STOKEN`（忽略空值与 `deleted`）。
pub(super) fn extract_set_cookie_stoken(headers: &reqwest::header::HeaderMap) -> Option<String> {
    for value in headers.get_all(reqwest::header::SET_COOKIE) {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        let first = raw.split(';').next().unwrap_or_default().trim();
        let Some((name, val)) = first.split_once('=') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("STOKEN") {
            let trimmed = val.trim();
            if !trimmed.is_empty()
                && !trimmed.eq_ignore_ascii_case("deleted")
                && trimmed.bytes().all(|c| c.is_ascii_graphic() && c != b';')
            {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WebRedirectAction {
    /// 需要到百度认证/同步域完成 `STOKEN` 握手
    AuthSync,
    /// 同域贴吧无权限降级跳转（如跳回 `/f?`、`/bawu2/platform/index`、`/home/`）
    PermissionDenied,
    /// 同域贴吧常规规范化跳转（可安全跟随）
    SameOriginFollow,
    /// 非白名单或无法识别的跳转目标
    Blocked,
}

pub(super) fn classify_web_redirect(target: &url::Url) -> WebRedirectAction {
    let Some(host) = target.host_str().map(str::to_ascii_lowercase) else {
        return WebRedirectAction::Blocked;
    };
    if !is_allowed_baidu_redirect_host(&host) {
        return WebRedirectAction::Blocked;
    }
    let path_lower = target.path().to_ascii_lowercase();
    let query_lower = target.query().unwrap_or_default().to_ascii_lowercase();
    if matches!(host.as_str(), "passport.baidu.com" | "wappass.baidu.com") {
        return WebRedirectAction::AuthSync;
    }
    if host == "tieba.baidu.com" {
        if path_lower.contains("auth")
            || path_lower.contains("sync")
            || path_lower.contains("stoken")
            || path_lower.contains("login")
            || query_lower.contains("stoken")
            || query_lower.contains("return_type=5")
        {
            return WebRedirectAction::AuthSync;
        }
        if path_lower == "/"
            || path_lower == "/f"
            || path_lower.starts_with("/f/")
            || path_lower == "/bawu2/platform/index"
            || path_lower.starts_with("/bawu2/platform/index")
            || path_lower.starts_with("/bawu2/platform/error")
            || path_lower.starts_with("/p/error")
            || path_lower.starts_with("/mo/q/error")
            || path_lower.starts_with("/home/")
            || path_lower.contains("noperm")
            || path_lower.contains("error")
        {
            return WebRedirectAction::PermissionDenied;
        }
        return WebRedirectAction::SameOriginFollow;
    }
    WebRedirectAction::AuthSync
}

pub(super) const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

pub(super) const MAX_HTML_BYTES: usize = 4 * 1024 * 1024;

pub(super) const FORUM_NAME_CACHE_MAX: usize = 4096;

pub(super) const FORUM_NAME_CACHE_TTL: Duration = Duration::from_secs(3600);

pub(super) const FIRST_POST_CACHE_MAX: usize = 4096;

pub(super) const AGREE_STRATEGY_TTL: Duration = Duration::from_secs(1800);

pub(super) const REPLY_APP_COOLDOWN_TTL: Duration = Duration::from_secs(300);

pub(super) const IM_TRANSPORT_COOLDOWN_TTL: Duration = Duration::from_secs(180);

pub(super) const COOLDOWN_MAP_MAX: usize = 512;

pub(super) const WEB_POST_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AgreeThreadStrategy {
    ZeroObj3,
    FirstPidObj3,
    FirstPidObj1,
}

pub(crate) async fn send(req: RequestBuilder) -> Result<Response> {
    let res = req.send().await.map_err(|e| {
        TiebaError::Network(if e.is_timeout() {
            "连接超时"
        } else {
            "请检查网络连接"
        })
    })?;
    if !res.status().is_success() {
        return Err(TiebaError::remote(res.status().as_u16().into()));
    }
    Ok(res)
}

pub(crate) async fn bytes_limited(mut res: Response, max_bytes: usize) -> Result<Vec<u8>> {
    if let Some(len) = res.content_length()
        && len as usize > max_bytes
    {
        return Err(TiebaError::Protocol("过大的响应"));
    }
    let mut data = Vec::new();
    while let Some(chunk) = res
        .chunk()
        .await
        .map_err(|_| TiebaError::Network("读取响应失败"))?
    {
        if data.len().saturating_add(chunk.len()) > max_bytes {
            return Err(TiebaError::Protocol("过大的响应"));
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

pub(crate) async fn bytes(res: Response) -> Result<Vec<u8>> {
    bytes_limited(res, MAX_RESPONSE_BYTES).await
}

pub(super) fn extract_charset(content_type: Option<&str>) -> Option<String> {
    let ct = content_type?;
    for part in ct.split(';').skip(1) {
        let mut kv = part.splitn(2, '=');
        let key = kv.next()?.trim().to_ascii_lowercase();
        if key == "charset" {
            let val = kv
                .next()?
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_ascii_lowercase();
            if !val.is_empty() {
                return Some(val);
            }
        }
    }
    None
}

/// 统一网页文本解码：优先尊重 Content-Type charset（gbk/gb2312/gb18030 统一走 GB18030），
/// 否则先尝试零拷贝 UTF-8，失败再回退 GB18030。严禁把原始 HTML 写入错误消息。
pub fn decode_web_text(body: &[u8], content_type: Option<&str>) -> Result<String> {
    if body.is_empty() {
        return Ok(String::new());
    }
    match extract_charset(content_type).as_deref() {
        Some("gbk" | "gb2312" | "gb18030" | "gb_2312-80" | "csgb2312") => {
            let (decoded, _, _) = encoding_rs::GB18030.decode(body);
            Ok(decoded.into_owned())
        }
        Some("utf-8" | "utf8") => std::str::from_utf8(body)
            .map(str::to_owned)
            .map_err(|_| TiebaError::Protocol("网页文本编码无效")),
        _ => {
            if let Ok(s) = std::str::from_utf8(body) {
                return Ok(s.to_owned());
            }
            let (decoded, _, _) = encoding_rs::GB18030.decode(body);
            Ok(decoded.into_owned())
        }
    }
}

/// 严格解析写接口响应中的整型状态码：
/// 优先读取显式存在且可解析为整数的 `"error_code"`，其次读取 `"no"`；
/// 若两者均缺失、为 `null` 或非合法整数，返回 `None`（绝不当作 `0` 报成功）。
pub(super) fn extract_write_error_code(v: &Value) -> Option<i64> {
    let parse_code = |raw: &Value| -> Option<i64> {
        match raw {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        }
    };
    if let Some(raw) = v.get("error_code") {
        return parse_code(raw);
    }
    if let Some(raw) = v.get("no") {
        return parse_code(raw);
    }
    None
}

/// 严格解析写接口状态码，兼容少数嵌套 `errno` / `/error/errno` 形态。
pub(super) fn extract_write_error_code_with_errno(v: &Value) -> Option<i64> {
    if let Some(raw) = v.get("error_code") {
        return match raw {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        };
    }
    if let Some(raw) = v.get("no") {
        return match raw {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        };
    }
    for raw in [v.get("errno"), v.pointer("/error/errno")]
        .into_iter()
        .flatten()
    {
        let parsed = match raw {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.trim().parse::<i64>().ok(),
            _ => None,
        };
        if parsed.is_some() {
            return parsed;
        }
    }
    None
}

/// 提取写接口/通用贴吧 JSON 响应中的错误说明文案。
pub(super) fn extract_write_error_msg(v: &Value) -> String {
    for candidate in [
        v.get("error_msg"),
        v.get("errmsg"),
        v.get("err_msg"),
        v.get("error"),
        v.pointer("/error/usermsg"),
        v.pointer("/error/errmsg"),
        v.pointer("/data/errmsg"),
        v.get("msg"),
        v.get("message"),
    ]
    .into_iter()
    .flatten()
    {
        let s = string(candidate);
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    String::new()
}

pub(super) fn write_error_message_from_msg(err_msg: &str, fallback: &'static str) -> &'static str {
    if err_msg.contains("验证码") || err_msg.contains("安全验证") {
        "需要在贴吧完成安全验证"
    } else if is_auth_error_msg(err_msg) {
        "登录状态已失效，请重新登录"
    } else if err_msg.contains("频繁") || err_msg.contains("风险") {
        "操作过于频繁，请稍后再试"
    } else if err_msg.contains("已删除") || err_msg.contains("已被删除") || err_msg.contains("不存在") {
        "内容不存在或已被删除"
    } else if err_msg.contains("禁言") || err_msg.contains("封禁") {
        "当前账号在此贴吧受限，无法操作"
    } else if err_msg.contains("权限") {
        "没有执行此操作的权限"
    } else {
        fallback
    }
}

pub(super) fn agree_remote_error(code: i64, err_msg: &str) -> TiebaError {
    let message = match code {
        1 | 110001 | 220034 => "当前账号需要重新登录或完成验证后再操作",
        300001 | 310002 => "该帖子或楼层已不存在",
        3280001 => "已经点过赞了",
        3280002 => "尚未点过赞",
        3280004 => "该帖子暂不支持点赞或状态已变更，请刷新后重试",
        3280005 => "新帖同步中，请稍后几秒再点赞",
        340006 | 340008 => "点赞操作过于频繁，请稍后再试",
        _ => write_error_message_from_msg(err_msg, "请稍后重试"),
    };
    TiebaError::remote_msg(code, message)
}

pub(super) fn checked(v: Value) -> Result<Value> {
    let mut found = false;
    for k in ["error_code", "no", "errno"] {
        if let Some(raw) = v.get(k) {
            found = true;
            let code = string(raw)
                .parse()
                .map_err(|_| TiebaError::Protocol("状态码"))?;
            if code != 0 {
                let raw_msg = extract_write_error_msg(&v);
                let err = TiebaError::remote_with_msg(code, &raw_msg);
                tracing::warn!(
                    code,
                    remote_msg = %raw_msg,
                    "贴吧接口返回业务错误"
                );
                return Err(err);
            }
        }
    }
    if !found {
        return Err(TiebaError::Protocol("操作结果"));
    }
    Ok(v)
}

pub(super) async fn json(req: RequestBuilder) -> Result<Value> {
    checked(
        serde_json::from_slice(&bytes(send(req).await?).await?)
            .map_err(|_| TiebaError::Protocol("响应，请检查登录状态"))?,
    )
}

// 只读查询可能返回空正文。写操作仍须通过 checked 严格校验状态码。
pub(super) async fn read_json(req: RequestBuilder) -> Result<Value> {
    let body = bytes(send(req).await?).await?;
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Value::Null);
    }
    let v: Value = serde_json::from_slice(&body).map_err(|_| TiebaError::Protocol("查询结果"))?;
    if ["error_code", "no", "errno"]
        .iter()
        .any(|key| v.get(key).is_some())
    {
        checked(v)
    } else {
        Ok(v)
    }
}

pub(super) fn decode<M: Message + Default>(data: &[u8], team: bool, cmd: u32) -> Result<M> {
    let bad = || TiebaError::Protocol("客户端数据");
    let r = w::Response::decode(data).map_err(|err| {
        tracing::warn!(
            cmd,
            stage = "envelope",
            error = %err,
            bytes = data.len(),
            "protobuf decode failed"
        );
        bad()
    })?;
    // getBawuInfo 的 data 和 error 字段编号与其他接口相反。
    let (err, data) = if team {
        (r.second, r.first)
    } else {
        (r.first, r.second)
    };
    if let Some(err) = err {
        let code = w::Error::decode(&*err)
            .map_err(|e| {
                tracing::warn!(
                    cmd,
                    stage = "error",
                    error = %e,
                    bytes = err.len(),
                    "protobuf decode failed"
                );
                bad()
            })?
            .errorno;
        if code != 0 {
            return Err(TiebaError::remote(code.into()));
        }
    }
    let payload = data.as_deref().ok_or_else(|| {
        tracing::warn!(
            cmd,
            stage = "payload_missing",
            "protobuf response missing data field"
        );
        bad()
    })?;
    M::decode(payload).map_err(|e| {
        tracing::warn!(
            cmd,
            stage = "payload",
            error = %e,
            bytes = payload.len(),
            "protobuf decode failed"
        );
        bad()
    })
}

/// 移动端 App 表单：凭据只放在请求体内，绝不进入地址参数。
pub(super) fn app_form_with_version(mut form: Form, b: &str, version: &str) -> Result<Form> {
    token(b, None)?;
    let fp = DeviceFingerprint::for_bduss(b);
    let has_key = |fields: &Form, key: &str| fields.iter().any(|(k, _)| k == key);
    if !has_key(&form, "BDUSS") {
        form.push(("BDUSS".into(), b.into()));
    }
    if !has_key(&form, "_client_type") {
        form.push(("_client_type".into(), "2".into()));
    }
    if !has_key(&form, "_client_version") {
        form.push(("_client_version".into(), version.into()));
    }
    if !has_key(&form, "_client_id") {
        form.push(("_client_id".into(), fp.client_id));
    }
    if !has_key(&form, "cuid") {
        form.push(("cuid".into(), fp.cuid));
    }
    if !has_key(&form, "cuid_galaxy2") {
        form.push(("cuid_galaxy2".into(), fp.cuid_galaxy2));
    }
    if !has_key(&form, "c3_aid") {
        form.push(("c3_aid".into(), fp.c3_aid));
    }
    if !has_key(&form, "net_type") {
        form.push(("net_type".into(), "1".into()));
    }
    Ok(sign_app(form))
}

pub(super) fn is_stale_tbs_error(err: &TiebaError) -> bool {
    match err {
        TiebaError::Remote { code, message } => {
            matches!(*code, 1 | 110000 | 110001 | 110002 | 220012)
                || message.to_ascii_lowercase().contains("tbs")
                || message.contains("参数已过期")
                || message.contains("页面已过期")
                || message.contains("令牌已过期")
                || message.contains("会话已过期")
                || message.contains("登录已过期")
                || message.contains("请求已过期")
        }
        _ => false,
    }
}

pub(super) fn is_app_auth_error_code(code: i64) -> bool {
    matches!(code, 1 | 110001 | 110002)
}

#[derive(Debug)]
pub(super) enum WriteAuthOutcome<T> {
    Ok(T),
    AuthFailed(i64),
    Fatal(TiebaError),
}

/// 写接口遇到 `code == 1 | 110001`（常见于刚登录账号带错域/未同步 `STOKEN` 或新签发 `BDUSS` 被 App 端拒收）时的三步自愈：
/// 1. 失效本地 `tbs` 与 `stoken` 缓存，强制向 `tieba.baidu.com` 同步真正的贴吧 `STOKEN` 并刷新 `tbs`；
/// 2. 仅使用新同步到的贴吧 `STOKEN`（若同步为空则**不带 `stoken` 字段**）重试一次 App 接口；
/// 3. 若 App 接口仍返回登录态错误，自动走网页端兜底（成功后由调用方标记冷却）；全部失败才返回真实错误码。
#[allow(clippy::too_many_arguments)]
pub(super) async fn recover_write_auth_error<
    T,
    Inv,
    InvFut,
    Sync,
    SyncFut,
    FetchTbs,
    FetchTbsFut,
    RetryOp,
    RetryOpFut,
    Fallback,
    FallbackFut,
>(
    initial_code: i64,
    fallback_tbs: String,
    invalidate: Inv,
    sync_stoken: Sync,
    fetch_tbs: FetchTbs,
    retry_app: RetryOp,
    web_fallback: Fallback,
    on_fallback_ok: impl FnOnce(),
    auth_error_message: &'static str,
) -> Result<T>
where
    Inv: FnOnce() -> InvFut,
    InvFut: std::future::Future<Output = ()>,
    Sync: FnOnce() -> SyncFut,
    SyncFut: std::future::Future<Output = Option<String>>,
    FetchTbs: FnOnce(Option<String>) -> FetchTbsFut,
    FetchTbsFut: std::future::Future<Output = Result<String>>,
    RetryOp: FnOnce(String, Option<String>) -> RetryOpFut,
    RetryOpFut: std::future::Future<Output = WriteAuthOutcome<T>>,
    Fallback: FnOnce(String, Option<String>) -> FallbackFut,
    FallbackFut: std::future::Future<Output = Result<Option<T>>>,
{
    invalidate().await;
    let synced_stoken = sync_stoken().await;
    let fresh_tbs = fetch_tbs(synced_stoken.clone())
        .await
        .unwrap_or(fallback_tbs);
    let final_code = match retry_app(fresh_tbs.clone(), synced_stoken.clone()).await {
        WriteAuthOutcome::Ok(val) => return Ok(val),
        WriteAuthOutcome::Fatal(err) => return Err(err),
        WriteAuthOutcome::AuthFailed(code) => code,
    };
    if let Ok(Some(val)) = web_fallback(fresh_tbs, synced_stoken).await {
        on_fallback_ok();
        return Ok(val);
    }
    Err(TiebaError::remote_msg(
        if final_code != 0 {
            final_code
        } else {
            initial_code
        },
        auth_error_message,
    ))
}

pub(super) async fn retry_with_fresh_tbs<T, Fetch, FetchFut, Invalidate, InvalidateFut, Op, OpFut>(
    mut fetch_tbs: Fetch,
    mut invalidate_tbs: Invalidate,
    mut op: Op,
) -> Result<T>
where
    Fetch: FnMut() -> FetchFut,
    FetchFut: std::future::Future<Output = Result<String>>,
    Invalidate: FnMut() -> InvalidateFut,
    InvalidateFut: std::future::Future<Output = ()>,
    Op: FnMut(String) -> OpFut,
    OpFut: std::future::Future<Output = Result<T>>,
{
    let tbs = fetch_tbs().await?;
    match op(tbs).await {
        Ok(val) => Ok(val),
        Err(err) if is_stale_tbs_error(&err) => {
            invalidate_tbs().await;
            let fresh_tbs = fetch_tbs().await?;
            op(fresh_tbs).await
        }
        Err(err) => Err(err),
    }
}

pub(super) fn build_thread_good_request(
    fid: i64,
    fname: &str,
    tid: i64,
    tbs: &str,
    is_good: bool,
) -> (&'static str, Form) {
    let mut form = form![
        "fid" => fid,
        "word" => fname,
        "z" => tid,
        "tbs" => tbs,
        "ntn" => if is_good { "set" } else { "ungood" },
    ];
    if is_good {
        form.push(("cid".into(), "0".into()));
    }
    ("/c/c/bawu/commitgood", form)
}

pub(super) fn build_thread_top_request(
    fid: i64,
    fname: &str,
    tid: i64,
    tbs: &str,
    is_top: bool,
) -> (&'static str, Form) {
    if is_top {
        (
            "/c/c/bawu/settop",
            form!["fid" => fid, "word" => fname, "z" => tid, "ntn" => "set", "tbs" => tbs],
        )
    } else {
        (
            "/c/c/bawu/deltop",
            form!["fid" => fid, "word" => fname, "z" => tid, "tbs" => tbs],
        )
    }
}

pub(super) fn app_form(form: Form, b: &str) -> Result<Form> {
    app_form_with_version(form, b, LEGACY)
}

pub(super) fn limit(qps: u32) -> DefaultDirectRateLimiter {
    RateLimiter::direct(Quota::per_second(
        NonZeroU32::new(qps).unwrap_or(NonZeroU32::MIN),
    ))
}

pub(super) fn limit_with_burst(qps: u32, burst: u32) -> DefaultDirectRateLimiter {
    let quota = Quota::per_second(NonZeroU32::new(qps).unwrap_or(NonZeroU32::MIN))
        .allow_burst(NonZeroU32::new(burst).unwrap_or(NonZeroU32::MIN));
    RateLimiter::direct(quota)
}

pub(super) type ContentKey = (i64, i64, Option<i64>);

pub(super) type DeleteOwnerKey = (String, ContentKey);

pub(super) fn actor_digest(bduss: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"tbprime-actor-v2:");
    hash.update(bduss.as_bytes());
    hex::encode(hash.finalize())
}

pub(super) fn token_cache_key(bduss: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"tbprime-tbs-cache-v1:");
    hash.update(bduss.trim().as_bytes());
    hex::encode(hash.finalize())
}

pub(super) fn is_auth_error_msg(msg: &str) -> bool {
    msg.contains("未登录")
        || msg.contains("登录失效")
        || msg.contains("登录状态")
        || msg.contains("重新登录")
        || msg.contains("请登录")
        || msg.contains("登录过期")
        || msg.contains("登录已过期")
}

pub(super) fn search_thread_sort_params(sort: ThreadSearchSort) -> (u8, u8, u8) {
    // 官方参数：st（5=最新, 2=相关度）、sm（1=按时间, 2=按相关度）、sort_type（1=时间倒序, 0=相关度）
    match sort {
        ThreadSearchSort::TimeDesc => (5, 1, 1),
        ThreadSearchSort::Relevance | ThreadSearchSort::ReplyDesc => (2, 2, 0),
    }
}

pub(super) fn should_skip_general_tab_list(query: &ForumThreadsQuery) -> bool {
    if query.is_general_tab == Some(false) {
        return true;
    }
    if query.is_general_tab == Some(true) {
        return false;
    }
    let name = query.tab_name.as_deref().unwrap_or("").trim();
    matches!(
        name,
        "精华" | "视频" | "直播" | "图片" | "投票" | "热门" | "最新" | "全部"
    )
}

pub(super) fn block_form(
    fid: i64,
    portrait: &str,
    day: u32,
    reason: &str,
    mode: LoopBanFlagMode,
) -> Result<Form> {
    if fid <= 0 || !matches!(parse_user_target(portrait)?,UserTarget::Portrait(p) if p==portrait) {
        return Err(TiebaError::Invalid("请提供正确的吧和用户标识"));
    }
    Ok(form![
        "day" => day,
        "fid" => fid,
        "is_loop_ban" => loop_ban_flag(day, mode)?,
        "ntn" => "banid",
        "portrait" => portrait,
        "reason" => reason,
        "word" => "-",
        "z" => 6,
    ])
}

pub(super) fn flag_is_true(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64() == Some(1) || n.as_u64() == Some(1),
        Value::String(s) => {
            let trimmed = s.trim();
            trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
        }
        _ => false,
    }
}

pub(super) fn vip_object_is_expired(v: &Value, now_ts: i64) -> bool {
    if !v.is_object() {
        return false;
    }
    ["e_time", "end_time", "expire_time"].iter().any(|k| {
        let ts = num(&v[*k]);
        ts > 1_000_000_000 && ts <= now_ts
    })
}

pub(super) fn vip_text_has_svip_hint(v: &Value) -> bool {
    const HINTS: [&str; 4] = ["svip", "super", "crown", "year"];
    ["icon_url", "v_name", "vip_name", "v_icon"].iter().any(|k| {
        let text = string(&v[*k]).to_ascii_lowercase();
        !text.is_empty() && HINTS.iter().any(|hint| text.contains(hint))
    })
}

pub(super) fn check_vip_obj(v: &Value, now_ts: i64) -> bool {
    if !v.is_object() || vip_object_is_expired(v, now_ts) {
        return false;
    }
    if flag_is_true(&v["is_svip"])
        || flag_is_true(&v["is_super_vip"])
        || flag_is_true(&v["super_vip"])
    {
        return true;
    }
    if matches!(num(&v["v_type"]), 2 | 3) {
        return true;
    }
    let v_status = num(&v["v_status"]);
    v_status >= 3 || (v_status >= 1 && vip_text_has_svip_hint(v))
}

pub(super) fn collect_vip_candidates(v: &Value) -> Vec<&Value> {
    let mut out = Vec::with_capacity(4);
    for cand in [
        &v["vipInfo"],
        &v["vip"],
        &v["user_info"]["vipInfo"],
        &v["user_info"]["vip"],
    ] {
        if cand.is_object() {
            out.push(cand);
        }
    }
    out
}

pub(super) fn has_non_empty_vip_info(v: &Value) -> bool {
    collect_vip_candidates(v)
        .into_iter()
        .any(|c| c.as_object().is_some_and(|m| !m.is_empty()))
}

pub(super) fn svip_at(v: &Value, now_ts: i64) -> bool {
    if !v.is_object() {
        return false;
    }
    if vip_object_is_expired(v, now_ts) {
        return false;
    }
    let candidates = collect_vip_candidates(v);
    if candidates.iter().any(|c| check_vip_obj(c, now_ts)) {
        return true;
    }
    if check_vip_obj(v, now_ts) {
        return true;
    }
    // 仅记录排序后的字段名（绝不记录值、昵称或凭据），便于未来百度字段变更排障
    for cand in candidates {
        if let Some(map) = cand.as_object()
            && !map.is_empty()
        {
            let mut keys: Vec<&str> = map.keys().map(String::as_str).collect();
            keys.sort_unstable();
            tracing::debug!(vip_keys = ?keys, "未匹配到超级会员标识");
        }
    }
    false
}

pub(super) fn checked_block_response(v: Value, day: u32) -> Result<Value> {
    if day > 10 {
        for k in ["error_code", "no", "errno"] {
            if let Some(raw) = v.get(k)
                && let Ok(code) = string(raw).parse::<i64>()
                && code != 0
                && !matches!(code, 1 | 401 | 110001 | 110002)
            {
                let err_msg = v
                    .get("error_msg")
                    .or_else(|| v.get("errmsg"))
                    .or_else(|| v.pointer("/error/errmsg"))
                    .or_else(|| v.pointer("/error/usermsg"))
                    .map(string)
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if ["超级会员", "会员", "天数", "30天", "90天", "权限不足", "svip"]
                    .iter()
                    .any(|kw| err_msg.contains(kw))
                {
                    return Err(TiebaError::remote_msg(
                        code,
                        "贴吧接口提示当前账号暂不支持 10 天以上封禁（需有效贴吧超级会员）",
                    ));
                }
            }
        }
    }
    checked(v)
}

pub(super) fn svip(v: &Value) -> bool {
    svip_at(v, Utc::now().timestamp())
}

