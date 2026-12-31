use tieba_prime_domain::AssistantPermissionDomain;
use super::*;
use std::collections::HashSet;

fn extract_api_routes_from_router_source() -> Vec<String> {
    let src = include_str!("../routes/mod.rs");
    let mut out = HashSet::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    while i + 6 < bytes.len() {
        if &bytes[i..i + 6] == b"\"/api/" {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end] != b'"' {
                end += 1;
            }
            if end < bytes.len() {
                let route = &src[start..end];
                // 排除单测中测试 origin 的样例 URL 或非路由片段
                if !route.contains('?') && !route.contains('#') {
                    out.insert(route.to_string());
                }
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    let mut sorted: Vec<String> = out.into_iter().collect();
    sorted.sort();
    sorted
}

#[test]
fn every_api_route_in_router_is_classified_without_drift() {
    let routes = extract_api_routes_from_router_source();
    assert!(
        routes.len() >= 150,
        "应当提取到完整路由集合，当前仅提取到 {} 条",
        routes.len()
    );

    let registered: HashSet<&str> = CAPABILITY_REGISTRY
        .iter()
        .map(|e| e.path_template)
        .collect();
    let denylisted: HashSet<&str> = DENYLISTED_ROUTES.iter().copied().collect();

    let mut missing = Vec::new();
    let mut overlap = Vec::new();

    for route in &routes {
        let in_reg = registered.contains(route.as_str());
        let in_deny = denylisted.contains(route.as_str());
        if !in_reg && !in_deny {
            missing.push(route.clone());
        }
        if in_reg && in_deny {
            overlap.push(route.clone());
        }
    }

    assert!(
        missing.is_empty(),
        "以下 /api/* 路由尚未在 CAPABILITY_REGISTRY 或 DENYLISTED_ROUTES 中登记，请补齐归类：{missing:?}"
    );
    assert!(
        overlap.is_empty(),
        "以下路由同时出现在白名单与黑名单，存在冲突：{overlap:?}"
    );
}

#[test]
fn denylisted_and_malformed_paths_are_strictly_rejected() {
    let blocked = [
        ("GET", "/api/accounts"),
        ("DELETE", "/api/accounts/acc-1"),
        ("POST", "/api/accounts/qr/start"),
        ("GET", "/api/models/providers"),
        ("POST", "/api/models/providers/p1/test"),
        ("POST", "/api/providers/discover-models"),
        ("POST", "/api/assistant/chat"),
        ("POST", "/api/assistant/confirm/tok-1"),
        ("POST", "/api/internal/desktop/account-cookies"),
        ("GET", "/api/media/stream"),
        ("GET", "/api/health"),
        ("GET", "/api/ws"),
        ("POST", "/api/auth/login"),
        ("GET", "/api/forums/../accounts"),
        ("GET", "/api/forums//123"),
        ("GET", "/api/forums/123?x=1"),
        ("GET", "/api/forums/123\nX-Injected: 1"),
    ];
    for (method, path) in blocked {
        assert!(
            is_denylisted_path(path),
            "路径应被黑名单或安全校验拦截：{path}"
        );
        assert!(
            match_capability(method, path).is_none(),
            "不应匹配到开放能力：{method} {path}"
        );
    }
}

#[test]
fn matches_templated_and_static_safe_routes() {
    let m1 = match_capability("GET", "/api/forums/12345/threads")
        .expect("should match forum threads");
    assert_eq!(m1.id, "forum_threads_list");
    assert_eq!(m1.domain, AssistantPermissionDomain::BrowseRead);
    assert!(!m1.force_confirm);

    let m2 = match_capability("POST", "/api/moderation/block")
        .expect("should match moderation block");
    assert_eq!(m2.domain, AssistantPermissionDomain::ModerationWrite);
    assert!(m2.force_confirm);

    let m3 = match_capability("POST", "/api/accounts/acc-1/sync-forums")
        .expect("allowlisted account sync-forums should match");
    assert_eq!(m3.id, "account_sync_forums");

    let m4 = match_capability("GET", "/api/knowledge/sync/status")
        .expect("knowledge sync status should match");
    assert_eq!(m4.id, "knowledge_sync_status");
}

#[test]
fn renders_clean_dynamic_summary_without_jargon() {
    let summary = render_dynamic_capability_summary();
    assert!(summary.contains("当前版本实时能力索引"));
    for forbidden in [
        "SillyTavern",
        "TauriTavern",
        "Lorebook",
        "Sidecar",
        "WebContentsView",
        "Confirm Token",
    ] {
        assert!(!summary.contains(forbidden));
    }
}
