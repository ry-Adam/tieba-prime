//! SMTP 邮件通知发送与错误脱敏

use lettre::message::header::ContentType;
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};

use crate::EngineError;

use super::ssrf::{resolve_and_validate_addrs, validate_smtp_host};
use super::{NotificationPayload, ResolvedNotificationChannel};

pub(super) async fn send_smtp_email(
    channel: &ResolvedNotificationChannel,
    payload: &NotificationPayload,
) -> Result<(), EngineError> {
    let raw_host = channel
        .smtp_host
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| EngineError::Notification("邮件渠道缺少 SMTP 主机".into()))?;
    let host = validate_smtp_host(raw_host).map_err(EngineError::Notification)?;
    let port = channel.smtp_port.unwrap_or(587);
    if port == 0 {
        return Err(EngineError::Notification("SMTP 端口无效".into()));
    }
    let addrs = resolve_and_validate_addrs(&host, port, false).await?;
    let pinned_ip = addrs[0].ip().to_string();

    let from_addr = channel
        .smtp_from
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| EngineError::Notification("邮件渠道缺少发件人地址".into()))?;
    let to_addr = channel
        .smtp_to
        .as_deref()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| EngineError::Notification("邮件渠道缺少收件人地址".into()))?;

    let email = Message::builder()
        .from(
            from_addr
                .parse()
                .map_err(|_| EngineError::Notification("发件人地址无效".into()))?,
        )
        .to(to_addr
            .parse()
            .map_err(|_| EngineError::Notification("收件人地址无效".into()))?)
        .subject(&payload.title)
        .header(ContentType::TEXT_PLAIN)
        .body(payload.body.clone())
        .map_err(|_| EngineError::Notification("构建邮件失败".into()))?;

    let tls_params = TlsParameters::builder(host.clone())
        .build()
        .map_err(|_| EngineError::Notification("SMTP TLS 初始化失败".into()))?;
    let tls = if port == 465 {
        Tls::Wrapper(tls_params)
    } else {
        Tls::Required(tls_params)
    };
    let mut builder = AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&pinned_ip)
        .port(port)
        .tls(tls)
        .timeout(Some(std::time::Duration::from_secs(15)));

    if let (Some(user), Some(pass)) = (
        channel.smtp_username.as_deref(),
        channel.smtp_password.as_deref(),
    )
        && !user.is_empty()
    {
        builder = builder.credentials(Credentials::new(user.to_string(), pass.to_string()));
    }

    let mailer = builder.build();
    mailer.send(email).await.map_err(|err| {
        let summary = sanitize_smtp_error(&err);
        tracing::warn!(reason = %summary, "SMTP 邮件发送失败");
        EngineError::Notification(summary)
    })?;
    Ok(())
}

/// 将底层 `lettre` SMTP 错误映射为安全、可理解的中文摘要，绝不透出内部 IP、端口、用户名或原始服务端横幅
fn sanitize_smtp_error(err: &lettre::transport::smtp::Error) -> String {
    if err.is_timeout() {
        return "SMTP 邮件发送超时（请检查网络连通性与服务器响应）".into();
    }
    if err.is_response() {
        return if err.is_transient() {
            "SMTP 服务端暂时拒绝请求（请稍后重试或检查发信频次限制）".into()
        } else {
            "SMTP 服务端拒绝发送（请检查发件人、收件人地址或授权凭据）".into()
        };
    }
    if err.is_client() {
        return "SMTP 客户端协议或配置异常（请检查服务器地址、端口及加密方式）".into();
    }
    redact_smtp_error_text(&err.to_string())
}

/// 对任意原始 SMTP / TCP 错误文本进行兜底分类脱敏，剔除 IP、端口、邮箱/账号与服务端原始回显
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn redact_smtp_error_text(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("auth")
        || lower.contains("535")
        || lower.contains("534")
        || lower.contains("530")
        || lower.contains("credential")
        || lower.contains("password")
        || lower.contains("login failed")
    {
        "SMTP 身份认证失败（请检查用户名或授权码）".into()
    } else if lower.contains("tls")
        || lower.contains("ssl")
        || lower.contains("certificate")
        || lower.contains("handshake")
    {
        "SMTP 加密连接建立失败（请检查 TLS/SSL 端口与证书配置）".into()
    } else if lower.contains("timed out") || lower.contains("timeout") {
        "SMTP 邮件发送超时（请检查网络连通性与服务器响应）".into()
    } else if lower.contains("connection refused")
        || lower.contains("unreachable")
        || lower.contains("dns")
        || lower.contains("resolve")
        || lower.contains("connect")
    {
        "SMTP 服务器连接失败（请检查主机地址、端口或防火墙设置）".into()
    } else {
        "SMTP 邮件发送失败（请检查服务器配置或授权凭据）".into()
    }
}
