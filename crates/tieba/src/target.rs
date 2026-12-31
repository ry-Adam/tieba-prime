use crate::gateway::{Result, TiebaError};
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserTarget {
    Portrait(String),
    TiebaUid(i64),
    /// 无前缀的数字无法区分两个编号体系，优先按贴吧号查找。
    Numeric(i64),
    UserName(String),
    Thread {
        tid: i64,
        pid: Option<i64>,
    },
}

fn number(s: &str) -> Result<i64> {
    s.parse()
        .ok()
        .filter(|n| *n > 0 && s.bytes().all(|c| c.is_ascii_digit()))
        .ok_or(TiebaError::Invalid("编号无效"))
}
fn tieba_url(s: &str) -> Option<Url> {
    let u = if s.starts_with('/') {
        Url::parse("https://tieba.baidu.com/").ok()?.join(s).ok()?
    } else if s.starts_with("tieba.baidu.com/") {
        Url::parse(&format!("https://{s}")).ok()?
    } else {
        Url::parse(s).ok()?
    };
    (matches!(u.scheme(), "http" | "https")
        && matches!(
            u.host_str(),
            Some("tieba.baidu.com" | "tieba.baidu.cn" | "tiebac.baidu.com" | "tieba.m.baidu.com")
        )
        && u.username().is_empty()
        && u.password().is_none())
    .then_some(u)
}
fn portrait(s: &str) -> Result<UserTarget> {
    let s = s.split(['?', '#']).next().unwrap_or_default();
    if s.is_empty() || s.len() > 128 {
        return Err(TiebaError::Invalid("用户标识无效"));
    }
    let parts: Vec<&str> = s.split('.').collect();
    if !matches!(parts.len(), 3 | 4)
        || parts[0] != "tb"
        || parts[1].is_empty()
        || parts[1].len() > 16
        || !parts[1].bytes().all(|b| b.is_ascii_digit())
        || !parts[2..].iter().all(|seg| {
            !seg.is_empty()
                && seg.len() <= 96
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
    {
        return Err(TiebaError::Invalid("用户标识无效"));
    }
    Ok(UserTarget::Portrait(s.into()))
}
pub fn parse_user_target(input: &str) -> Result<UserTarget> {
    let s = input.trim();
    if s.is_empty() {
        return Err(TiebaError::Invalid("请输入用户标识"));
    }
    if let Some((_, tail)) = s.split_once("贴吧号#") {
        let (id, _) = tail
            .split_once('#')
            .ok_or(TiebaError::Invalid("分享口令不完整"))?;
        return Ok(UserTarget::TiebaUid(number(id)?));
    }
    if s.starts_with("tb.") {
        let stripped = s.split(['?', '#']).next().unwrap_or_default();
        return portrait(stripped);
    }
    if s.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(UserTarget::Numeric(number(s)?));
    }
    if let Some(url) = tieba_url(s) {
        let param = |key: &str| {
            url.query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
        };
        let path = url.path().trim_end_matches('/');
        if matches!(
            path,
            "/home/main" | "/home" | "/mo/q/homepage" | "/home/other"
        ) {
            if let Some(id) = param("id") {
                return portrait(&id);
            }
            if let Some(un) = param("un").filter(|un| !un.trim().is_empty()) {
                return Ok(UserTarget::UserName(un));
            }
        }
        let tid = path.strip_prefix("/p/").map(str::to_owned).or_else(|| {
            if matches!(path, "/mo/q/m" | "/f" | "/p" | "/mo/q/pb") {
                param("kz").or_else(|| param("tid"))
            } else {
                None
            }
        });
        if let Some(tid) = tid {
            let pid = param("pid").or_else(|| {
                url.fragment()
                    .filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
                    .map(str::to_owned)
            });
            return Ok(UserTarget::Thread {
                tid: number(&tid)?,
                pid: pid.as_deref().map(number).transpose()?,
            });
        }
        return Err(TiebaError::Invalid("无法识别贴吧链接"));
    }
    if s.contains("://") || s.starts_with('/') || s.contains(['\n', '\r']) {
        return Err(TiebaError::Invalid("请使用贴吧个人页或帖子链接"));
    }
    Ok(UserTarget::UserName(s.into()))
}

/// 仅展开贴吧的跳转页，保留目标链接本身的转义，拒绝脚本协议。
pub fn unwrap_tieba_redirect_url(url: &str) -> String {
    if let Some(u) = tieba_url(url)
        && u.path() == "/mo/q/checkurl"
        && let Some((_, dest)) = u.query_pairs().find(|(k, _)| k == "url")
        && Url::parse(&dest)
            .is_ok_and(|v| matches!(v.scheme(), "https" | "http") && v.host().is_some())
    {
        return dest.into_owned();
    }
    url.to_owned()
}

#[cfg(test)]
mod tests {
    use super::{UserTarget::*, *};
    #[test]
    fn identities() {
        for input in [
            " tb.1.a_b-c ",
            "https://tieba.baidu.com/home/main?x=a&id=tb.1.a_b-c",
        ] {
            assert_eq!(
                parse_user_target(input).unwrap(),
                Portrait("tb.1.a_b-c".into())
            )
        }
        assert_eq!(
            parse_user_target("@XXX@给你分享了贴吧号#1234567890#整段复制...").unwrap(),
            TiebaUid(1234567890)
        );
        assert_eq!(
            parse_user_target("1234567890").unwrap(),
            Numeric(1234567890)
        );
        for s in ["小 明", "/home/main?un=%E5%B0%8F+%E6%98%8E"] {
            assert_eq!(parse_user_target(s).unwrap(), UserName("小 明".into()))
        }
    }
    #[test]
    fn threads() {
        for s in [
            "https://tieba.baidu.com/p/42?pid=99#99",
            "tieba.baidu.com/p/42#99",
            "/mo/q/m?kz=42&pid=99",
        ] {
            assert_eq!(
                parse_user_target(s).unwrap(),
                Thread {
                    tid: 42,
                    pid: Some(99)
                }
            )
        }
        assert_eq!(
            parse_user_target("/p/42").unwrap(),
            Thread { tid: 42, pid: None }
        );
        for s in [
            "",
            "tb.1.",
            "0",
            "/p/x",
            "/p/42?pid=no",
            "https://tieba.baidu.com.invalid/p/42",
            "贴吧号#12",
            "999999999999999999999999999",
        ] {
            assert!(parse_user_target(s).is_err())
        }
    }
    #[test]
    fn redirect() {
        assert_eq!(
            unwrap_tieba_redirect_url(
                "/mo/q/checkurl?x=3&url=https%3A%2F%2Fexample.org%2Fa%3Fx%3D%2520%26b%3D1"
            ),
            "https://example.org/a?x=%20&b=1"
        );
        for s in [
            "https://example.org",
            "https://bad.example/mo/q/checkurl?url=http://example.org",
            "/mo/q/checkurl?url=javascript%3Aalert(1)",
            "/mo/q/checkurl",
        ] {
            assert_eq!(unwrap_tieba_redirect_url(s), s)
        }
    }

    #[test]
    fn parse_user_target_strips_fragment_and_accepts_three_and_four_segment_portraits() {
        assert_eq!(
            parse_user_target("tb.1.abc_def#section").unwrap(),
            UserTarget::Portrait("tb.1.abc_def".into())
        );
        assert_eq!(
            parse_user_target("tb.1.abc_def?t=123#frag").unwrap(),
            UserTarget::Portrait("tb.1.abc_def".into())
        );
        assert_eq!(
            parse_user_target("tb.1.f348069d.mz_OGAuxmGFpTkByHMzyVA").unwrap(),
            UserTarget::Portrait("tb.1.f348069d.mz_OGAuxmGFpTkByHMzyVA".into())
        );
        assert_eq!(
            parse_user_target("tb.1.459315a8.BxK3qFXjpJ8ZUlHLFpca8g?t=1700000000").unwrap(),
            UserTarget::Portrait("tb.1.459315a8.BxK3qFXjpJ8ZUlHLFpca8g".into())
        );
        assert_eq!(
            parse_user_target("tb.1.abc.extra").unwrap(),
            UserTarget::Portrait("tb.1.abc.extra".into())
        );
        assert_eq!(
            parse_user_target(
                "https://tieba.baidu.com/home/main?id=tb.1.f348069d.mz_OGAuxmGFpTkByHMzyVA?t=123"
            )
            .unwrap(),
            UserTarget::Portrait("tb.1.f348069d.mz_OGAuxmGFpTkByHMzyVA".into())
        );
        for bad in [
            "tb.1.a.b.c",
            "tb.1.abc.",
            "tb.1..abc",
            "tb.1.abc..def",
            "tb.1.abc/../def",
            "tb.1.abc\\def",
            "tb.1.abc def",
            "tb.x.abc.def",
        ] {
            assert!(parse_user_target(bad).is_err(), "expected err for {bad}");
        }
        let too_long = format!("tb.1.{}", "a".repeat(130));
        assert!(parse_user_target(&too_long).is_err());
    }
}
