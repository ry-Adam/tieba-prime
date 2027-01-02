//! 应用内统一能力注册表、动态发现检索与防漂移安全边界
//!
//! 本模块维护当前版本所有向全局 AI 助手开放的安全业务接口目录（`CAPABILITY_REGISTRY`）
//! 与严格禁止触碰的敏感/递归/内部路由黑名单（`DENYLISTED_ROUTES`）。
//! 单测通过 `include_str!("routes/mod.rs")` 校验 100% `/api/*` 路由零遗漏归类。

use std::collections::BTreeMap;

use serde::Serialize;
use tieba_prime_domain::AssistantPermissionDomain;

/// 单条已注册的应用接口能力描述
#[derive(Debug, Clone, Copy)]
pub struct CapabilityEntry {
    pub id: &'static str,
    pub method: &'static str,
    pub path_template: &'static str,
    pub title_zh: &'static str,
    pub summary_zh: &'static str,
    pub category_zh: &'static str,
    pub domain: AssistantPermissionDomain,
    pub force_confirm: bool,
    pub query_hint: &'static str,
    pub body_hint: &'static str,
}

/// 面向 AI 助手 `discover_capabilities` 工具返回的结构化能力条目
#[derive(Debug, Clone, Serialize)]
pub struct CapabilityView {
    pub id: &'static str,
    pub method: &'static str,
    pub path_template: &'static str,
    pub title_zh: &'static str,
    pub summary_zh: &'static str,
    pub category_zh: &'static str,
    pub domain: AssistantPermissionDomain,
    pub force_confirm: bool,
    pub query_hint: &'static str,
    pub body_hint: &'static str,
}

impl From<&CapabilityEntry> for CapabilityView {
    fn from(e: &CapabilityEntry) -> Self {
        Self {
            id: e.id,
            method: e.method,
            path_template: e.path_template,
            title_zh: e.title_zh,
            summary_zh: e.summary_zh,
            category_zh: e.category_zh,
            domain: e.domain,
            force_confirm: e.force_confirm,
            query_hint: e.query_hint,
            body_hint: e.body_hint,
        }
    }
}

/// 严格禁止动态调用接触的路由清单（涉及凭据/密钥/鉴权/助手递归/内嵌桌面/媒体流/底层探测）
pub const DENYLISTED_ROUTES: &[&str] = &[
    // 系统与鉴权
    "/api/health",
    "/api/bootstrap",
    "/api/system/update/check",
    "/api/system/update/prefs",
    "/api/system/retention/run",
    "/api/privacy/users/{portrait}",
    "/api/events",
    "/api/ws",
    "/api/auth/login",
    "/api/auth/logout",
    "/api/auth/ws-ticket",
    // 媒体流与内部桌面通道
    "/api/media/stream",
    "/api/media/avatar/{portrait}",
    "/api/internal/desktop/account-cookies",
    // 账号凭据/登录/删除接口（仅少数安全维护子路由在白名单开放）
    "/api/accounts",
    "/api/accounts/{id}",
    "/api/accounts/{id}/check",
    "/api/accounts/qr/start",
    "/api/accounts/qr/poll",
    "/api/accounts/from-browser",
    // 模型服务商密钥与发现接口
    "/api/providers/discover-models",
    "/api/models/providers",
    "/api/models/providers/{id}",
    "/api/models/providers/{id}/test",
    "/api/models/routing",
    "/api/models/catalog/refresh",
    // AI 助手自身接口（严格防递归自调用）
    "/api/assistant/config",
    "/api/assistant/chat",
    "/api/assistant/chat/stream",
    "/api/assistant/transcribe",
    "/api/assistant/sessions",
    "/api/assistant/sessions/{session_id}",
    "/api/assistant/sessions/{session_id}/messages",
    "/api/assistant/sessions/{session_id}/rp",
    "/api/assistant/sessions/{session_id}/prompt-preview",
    "/api/assistant/sessions/{session_id}/greeting",
    "/api/assistant/sessions/{session_id}/messages/{message_id}",
    "/api/assistant/sessions/{session_id}/messages/{message_id}/regenerate",
    "/api/assistant/rp/overview",
    "/api/assistant/rp/characters",
    "/api/assistant/rp/characters/import",
    "/api/assistant/rp/characters/{id}",
    "/api/assistant/rp/characters/{id}/export",
    "/api/assistant/rp/personas",
    "/api/assistant/rp/personas/{id}",
    "/api/assistant/rp/presets",
    "/api/assistant/rp/presets/import",
    "/api/assistant/rp/presets/{id}",
    "/api/assistant/rp/presets/{id}/export",
    "/api/assistant/rp/lore-packs",
    "/api/assistant/rp/lore-packs/import",
    "/api/assistant/rp/lore-packs/{pack_id}",
    "/api/assistant/rp/lore-packs/{pack_id}/export",
    "/api/assistant/confirm/{token}",
    "/api/assistant/draft-reply",
    "/api/assistant/profile",
    "/api/assistant/profile/rebuild",
    "/api/assistant/memories",
    "/api/assistant/memories/{id}",
];

/// 允许动态调用的账号维护子路由白名单（其余 `/api/accounts*` 一律进黑名单）
const ALLOWED_ACCOUNT_SUBROUTES: &[&str] = &[
    "/api/accounts/{id}/sync-forums",
    "/api/accounts/{id}/unfollow/preview",
    "/api/accounts/{id}/unfollow/execute",
    "/api/accounts/{id}/self-posts/scan",
    "/api/accounts/{id}/self-posts/delete",
];

mod browse_routes;
mod moderation_routes;
mod ops_system_routes;

const TOTAL_CAPABILITIES: usize = browse_routes::ROUTES.len()
    + moderation_routes::ROUTES.len()
    + ops_system_routes::ROUTES.len();

const fn concat_capabilities() -> [CapabilityEntry; TOTAL_CAPABILITIES] {
    let mut out = [browse_routes::ROUTES[0]; TOTAL_CAPABILITIES];
    let mut idx = 0usize;

    let mut i = 0usize;
    while i < browse_routes::ROUTES.len() {
        out[idx] = browse_routes::ROUTES[i];
        idx += 1;
        i += 1;
    }

    let mut i = 0usize;
    while i < moderation_routes::ROUTES.len() {
        out[idx] = moderation_routes::ROUTES[i];
        idx += 1;
        i += 1;
    }

    let mut i = 0usize;
    while i < ops_system_routes::ROUTES.len() {
        out[idx] = ops_system_routes::ROUTES[i];
        idx += 1;
        i += 1;
    }

    out
}

#[allow(clippy::large_const_arrays)]
const ALL_CAPABILITIES: [CapabilityEntry; TOTAL_CAPABILITIES] = concat_capabilities();

/// 当前版本全部安全开放的业务 `/api/*` 能力注册表
pub const CAPABILITY_REGISTRY: &[CapabilityEntry] = &ALL_CAPABILITIES;

/// 检查请求路径是否安全（禁止路径穿越、双斜杠、查询串/片段注入、控制字符）
pub fn is_safe_api_path(path: &str) -> bool {
    if !path.starts_with("/api/") {
        return false;
    }
    if path.len() > 256 {
        return false;
    }
    if path.contains("..")
        || path.contains("//")
        || path.contains('\\')
        || path.contains('?')
        || path.contains('#')
        || path.contains('%')
        || path.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return false;
    }
    true
}

fn path_matches_template(template: &str, actual: &str) -> bool {
    let t_segs: Vec<&str> = template.trim_end_matches('/').split('/').collect();
    let a_segs: Vec<&str> = actual.trim_end_matches('/').split('/').collect();
    if t_segs.len() != a_segs.len() {
        return false;
    }
    for (t, a) in t_segs.iter().zip(a_segs.iter()) {
        if t.starts_with('{') && t.ends_with('}') && t.len() > 2 {
            if a.is_empty() || *a == "." || *a == ".." {
                return false;
            }
        } else if t != a {
            return false;
        }
    }
    true
}

/// 判断请求路径是否命中严格黑名单（含前缀规则与精确模板）
pub fn is_denylisted_path(path: &str) -> bool {
    if !is_safe_api_path(path) {
        return true;
    }
    let normalized = path.trim_end_matches('/');

    // 显式白名单内的安全账号维护子路由放行检查
    if normalized.starts_with("/api/accounts") {
        let allowed = ALLOWED_ACCOUNT_SUBROUTES
            .iter()
            .any(|tpl| path_matches_template(tpl, normalized));
        return !allowed;
    }

    // 强前缀黑名单：模型密钥、助手递归、桌面内部、鉴权、媒体流、基础探测
    const DENY_PREFIXES: &[&str] = &[
        "/api/providers",
        "/api/models/providers",
        "/api/assistant",
        "/api/desktop",
        "/api/internal",
        "/api/media",
        "/api/auth",
        "/api/ws",
        "/api/health",
        "/api/bootstrap",
        "/api/events",
    ];
    for prefix in DENY_PREFIXES {
        if normalized == *prefix || normalized.starts_with(&format!("{prefix}/")) {
            return true;
        }
    }

    DENYLISTED_ROUTES
        .iter()
        .any(|tpl| path_matches_template(tpl, normalized))
}

/// 按 HTTP 方法与请求路径精确匹配已注册能力（命中黑名单或非法路径一律返回 `None`）
pub fn match_capability(method: &str, path: &str) -> Option<&'static CapabilityEntry> {
    if !is_safe_api_path(path) || is_denylisted_path(path) {
        return None;
    }
    let method_upper = method.trim().to_ascii_uppercase();
    let normalized_path = path.trim_end_matches('/');
    CAPABILITY_REGISTRY.iter().find(|entry| {
        entry.method == method_upper && path_matches_template(entry.path_template, normalized_path)
    })
}

/// 面向 `discover_capabilities` 工具的实时检索
pub fn search_capabilities(
    query: Option<&str>,
    category: Option<&str>,
    method: Option<&str>,
    limit: usize,
) -> Vec<CapabilityView> {
    let q = query.map(|s| s.trim().to_lowercase()).unwrap_or_default();
    let cat = category.map(|s| s.trim().to_lowercase()).unwrap_or_default();
    let m = method
        .map(|s| s.trim().to_ascii_uppercase())
        .unwrap_or_default();
    let cap = limit.clamp(1, 50);

    CAPABILITY_REGISTRY
        .iter()
        .filter(|e| {
            if !m.is_empty() && e.method != m {
                return false;
            }
            if !cat.is_empty() && !e.category_zh.to_lowercase().contains(&cat) {
                return false;
            }
            if !q.is_empty() {
                let hay = format!(
                    "{} {} {} {} {}",
                    e.id, e.path_template, e.title_zh, e.summary_zh, e.category_zh
                )
                .to_lowercase();
                return hay.contains(&q);
            }
            true
        })
        .take(cap)
        .map(CapabilityView::from)
        .collect()
}

/// 动态汇总当前应用开放接口能力摘要，用于注入 AI 助手系统提示词（替代容易过时的手写清单）
pub fn render_dynamic_capability_summary() -> String {
    let mut by_cat: BTreeMap<&'static str, (usize, usize)> = BTreeMap::new();
    let mut total_read = 0usize;
    let mut total_write = 0usize;
    for entry in CAPABILITY_REGISTRY {
        let slot = by_cat.entry(entry.category_zh).or_insert((0, 0));
        if entry.method == "GET" {
            slot.0 += 1;
            total_read += 1;
        } else {
            slot.1 += 1;
            total_write += 1;
        }
    }

    let cat_lines: Vec<String> = by_cat
        .into_iter()
        .map(|(cat, (r, w))| format!("- {cat}：只读 {r} 项 / 写操作 {w} 项"))
        .collect();

    format!(
        "当前版本实时能力索引（共开放 {} 项业务接口：只读 {} 项，受控写操作 {} 项）：\n{}\n如需调用未在常用工具直连的接口，请先用「检索可用接口」查询路径模板与参数提示，再通过「调用应用接口」在权限与确认卡护栏下执行。",
        CAPABILITY_REGISTRY.len(),
        total_read,
        total_write,
        cat_lines.join("\n")
    )
}


#[cfg(test)]
mod tests;
