//! 静态前端资源托管：优先读取运行目录 `apps/web/dist`（或 `TIEBA_PRIME_WEB_DIR`），可选内置 `embed-web` 资源，最后回退内置提示页。

use std::path::{Component, Path, PathBuf};

use axum::{
    body::Body,
    http::{HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "fallback_static/"]
struct FallbackAssets;

#[cfg(feature = "embed-web")]
#[derive(Embed)]
#[folder = "../../apps/web/dist"]
struct EmbeddedWebAssets;

fn runtime_web_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("TIEBA_PRIME_WEB_DIR") {
        let p = PathBuf::from(dir);
        if p.is_dir() {
            return Some(p);
        }
    }
    for candidate in ["/app/web", "apps/web/dist"] {
        let p = PathBuf::from(candidate);
        if p.is_dir() {
            return Some(p);
        }
    }
    None
}

fn safe_relative_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim_start_matches('/');
    if trimmed.is_empty() {
        return Some(PathBuf::from("index.html"));
    }
    let path = Path::new(trimmed);
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        Some(PathBuf::from("index.html"))
    } else {
        Some(clean)
    }
}

const STATIC_EXTENSIONS: &[&str] = &[
    "js", "mjs", "css", "map", "png", "jpg", "jpeg", "webp", "gif", "svg", "ico", "woff", "woff2",
    "ttf", "json", "wasm",
];

fn is_asset_request(req_path: &str, rel: &Path) -> bool {
    if req_path.starts_with("/assets/") || req_path == "/assets" {
        return true;
    }
    rel.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| STATIC_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
}

fn cache_control_for(path: &str, is_spa_html: bool) -> &'static str {
    if is_spa_html || path == "index.html" {
        "no-cache"
    } else if path.starts_with("assets/") || path.starts_with("/assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=3600"
    }
}

fn build_response(path: &str, bytes: Vec<u8>, is_fallback: bool, is_spa_html: bool) -> Response {
    let lower = path.to_ascii_lowercase();
    let content_type = if lower.ends_with(".js") || lower.ends_with(".mjs") {
        "text/javascript; charset=utf-8".to_string()
    } else {
        mime_guess::from_path(path)
            .first_or_octet_stream()
            .as_ref()
            .to_string()
    };
    let mut resp = Response::new(Body::from(bytes));
    *resp.status_mut() = StatusCode::OK;
    if let Ok(hv) = HeaderValue::from_str(&content_type) {
        resp.headers_mut().insert(header::CONTENT_TYPE, hv);
    }
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control_for(path, is_spa_html)),
    );
    // Wave 3C (R5-P2-5): 静态资源与 SPA 入口统一附带基础安全响应头
    resp.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    resp.headers_mut().insert(
        header::X_FRAME_OPTIONS,
        HeaderValue::from_static("DENY"),
    );
    resp.headers_mut().insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    resp.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https: http:; media-src 'self' https: http: blob: data:; font-src 'self' data:; connect-src 'self' ws: wss: http: https:; frame-ancestors 'none'; base-uri 'self'",
        ),
    );
    if is_fallback {
        resp.headers_mut().insert(
            header::HeaderName::from_static("x-tieba-prime-fallback"),
            HeaderValue::from_static("1"),
        );
    }
    resp
}

pub(crate) async fn serve_static_from(uri: Uri, runtime_dir: Option<&Path>) -> Response {
    let req_path = uri.path();
    if req_path.starts_with("/api/") || req_path == "/api" {
        return (
            StatusCode::NOT_FOUND,
            axum::Json(serde_json::json!({
                "ok": false,
                "error": "未找到对应的接口地址",
                "code": "not_found"
            })),
        )
            .into_response();
    }

    let Some(rel) = safe_relative_path(req_path) else {
        return (StatusCode::BAD_REQUEST, "Invalid path").into_response();
    };
    let rel_str = rel.to_string_lossy().replace('\\', "/");
    let asset_req = is_asset_request(req_path, &rel);

    if let Some(base) = runtime_dir {
        let Ok(canon_base) = tokio::fs::canonicalize(base).await else {
            return (StatusCode::NOT_FOUND, "Not Found").into_response();
        };
        let candidate = base.join(&rel);
        if let Ok(meta) = tokio::fs::symlink_metadata(&candidate).await {
            let Ok(canon_candidate) = tokio::fs::canonicalize(&candidate).await else {
                // 悬空符号链接若为静态资源直接拒绝，避免越界探测
                if meta.file_type().is_symlink() {
                    return (StatusCode::FORBIDDEN, "Forbidden").into_response();
                }
                return (StatusCode::NOT_FOUND, "Not Found").into_response();
            };
            if !canon_candidate.starts_with(&canon_base) {
                return (StatusCode::FORBIDDEN, "Forbidden").into_response();
            }
            if canon_candidate.is_file()
                && let Ok(bytes) = tokio::fs::read(&canon_candidate).await
            {
                return build_response(&rel_str, bytes, false, rel_str == "index.html");
            }
        }
        if asset_req {
            // 静态资源缺失绝不回退到 index.html，避免代码分包旧 chunk 返回 200 HTML
            return (StatusCode::NOT_FOUND, "Not Found").into_response();
        }
        let spa_index = base.join("index.html");
        if tokio::fs::symlink_metadata(&spa_index).await.is_ok() {
            let Ok(canon_index) = tokio::fs::canonicalize(&spa_index).await else {
                return (StatusCode::FORBIDDEN, "Forbidden").into_response();
            };
            if !canon_index.starts_with(&canon_base) {
                return (StatusCode::FORBIDDEN, "Forbidden").into_response();
            }
            if canon_index.is_file()
                && let Ok(bytes) = tokio::fs::read(&canon_index).await
            {
                return build_response("index.html", bytes, false, true);
            }
        }
    }

    #[cfg(feature = "embed-web")]
    {
        if let Some(file) = EmbeddedWebAssets::get(rel_str.as_ref()) {
            return build_response(
                rel_str.as_ref(),
                file.data.into_owned(),
                false,
                rel_str == "index.html",
            );
        }
        if asset_req {
            // 内置轻享版静态资源缺失同样直接返回 404，绝不回退 HTML
            return (StatusCode::NOT_FOUND, "Not Found").into_response();
        }
        if let Some(index) = EmbeddedWebAssets::get("index.html") {
            return build_response("index.html", index.data.into_owned(), false, true);
        }
    }

    if let Some(file) = FallbackAssets::get(rel_str.as_ref()) {
        return build_response(
            rel_str.as_ref(),
            file.data.into_owned(),
            true,
            rel_str == "index.html",
        );
    }
    if asset_req {
        return (StatusCode::NOT_FOUND, "Not Found").into_response();
    }
    if let Some(index) = FallbackAssets::get("index.html") {
        return build_response("index.html", index.data.into_owned(), true, true);
    }

    (StatusCode::NOT_FOUND, "Not Found").into_response()
}

pub async fn static_handler(uri: Uri) -> Response {
    let dir = runtime_web_dir();
    serve_static_from(uri, dir.as_deref()).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_web_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tieba-prime-embed-test-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(dir.join("assets")).expect("create assets dir");
        std::fs::write(dir.join("index.html"), "<!doctype html><html><body>SPA</body></html>")
            .expect("write index.html");
        std::fs::write(dir.join("assets/app-1234.js"), "console.log('ok');")
            .expect("write app chunk");
        std::fs::write(dir.join("favicon.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\"/>")
            .expect("write favicon");
        dir
    }

    #[tokio::test]
    async fn missing_asset_returns_404_not_html() {
        let dir = temp_web_dir("missing-asset");
        for path in [
            "/assets/nonexistent-abc123.js",
            "/assets/old-style.css",
            "/missing.js",
            "/missing.wasm",
        ] {
            let resp = serve_static_from(path.parse().unwrap(), Some(&dir)).await;
            assert_eq!(resp.status(), StatusCode::NOT_FOUND, "path={path}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn existing_hashed_asset_has_immutable_cache_and_js_mime() {
        let dir = temp_web_dir("hashed-asset");
        let resp = serve_static_from("/assets/app-1234.js".parse().unwrap(), Some(&dir)).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=31536000, immutable")
        );
        let ct = resp
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(ct.contains("javascript"), "unexpected content-type: {ct}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn spa_root_and_deep_path_return_no_cache_html() {
        let dir = temp_web_dir("spa-fallback");
        for path in ["/", "/forum/1001", "/settings/rules"] {
            let resp = serve_static_from(path.parse().unwrap(), Some(&dir)).await;
            assert_eq!(resp.status(), StatusCode::OK, "path={path}");
            assert_eq!(
                resp.headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("no-cache"),
                "path={path}"
            );
            let ct = resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(ct.contains("text/html"), "path={path}, ct={ct}");
        }
        let favicon = serve_static_from("/favicon.svg".parse().unwrap(), Some(&dir)).await;
        assert_eq!(favicon.status(), StatusCode::OK);
        assert_eq!(
            favicon
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=3600")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn symlink_escape_outside_web_dir_is_forbidden() {
        let dir = temp_web_dir("symlink-escape");
        let outside = temp_web_dir("symlink-secret");
        let secret_file = outside.join("secret.txt");
        std::fs::write(&secret_file, "TOP_SECRET").unwrap();
        let escape_link = dir.join("escape.txt");
        std::os::unix::fs::symlink(&secret_file, &escape_link).unwrap();

        let resp = serve_static_from("/escape.txt".parse().unwrap(), Some(&dir)).await;
        assert_eq!(resp.status(), StatusCode::FORBIDDEN);

        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(outside);
    }

    #[cfg(feature = "embed-web")]
    #[tokio::test]
    async fn embedded_web_serves_spa_and_assets_without_fallback() {
        for path in ["/", "/forum/1001", "/settings/rules"] {
            let resp = serve_static_from(path.parse().unwrap(), None).await;
            assert_eq!(resp.status(), StatusCode::OK, "path={path}");
            assert!(
                resp.headers().get("x-tieba-prime-fallback").is_none(),
                "path={path} should not use fallback header"
            );
            assert_eq!(
                resp.headers()
                    .get(header::CACHE_CONTROL)
                    .and_then(|v| v.to_str().ok()),
                Some("no-cache"),
                "path={path}"
            );
            let ct = resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            assert!(ct.contains("text/html"), "path={path}, ct={ct}");
            let body = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
                .await
                .unwrap();
            assert!(!body.is_empty(), "path={path} returned empty HTML");
        }

        let missing = serve_static_from("/assets/does-not-exist-lite.js".parse().unwrap(), None).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        let asset_path = EmbeddedWebAssets::iter()
            .find(|p| p.starts_with("assets/") && p.ends_with(".js"))
            .expect("expected at least one JS asset in EmbeddedWebAssets");
        let uri: Uri = format!("/{asset_path}").parse().unwrap();
        let asset_resp = serve_static_from(uri, None).await;
        assert_eq!(asset_resp.status(), StatusCode::OK);
        assert!(asset_resp.headers().get("x-tieba-prime-fallback").is_none());
        assert_eq!(
            asset_resp
                .headers()
                .get(header::CACHE_CONTROL)
                .and_then(|v| v.to_str().ok()),
            Some("public, max-age=31536000, immutable")
        );
    }

    #[cfg(not(feature = "embed-web"))]
    #[tokio::test]
    async fn without_embed_web_uses_fallback_header() {
        let resp = serve_static_from("/".parse().unwrap(), None).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers()
                .get("x-tieba-prime-fallback")
                .and_then(|v| v.to_str().ok()),
            Some("1")
        );
    }

    #[test]
    fn build_response_sets_media_src_csp_and_js_content_type() {
        let resp = build_response(
            "theme-init.js",
            b"window.__themeInit = true;".to_vec(),
            false,
            false,
        );
        assert_eq!(
            resp.headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok()),
            Some("text/javascript; charset=utf-8")
        );
        let csp = resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|v| v.to_str().ok())
            .expect("missing CSP header");
        assert!(csp.contains("script-src 'self'"), "csp={csp}");
        assert!(
            csp.contains("media-src 'self' https: http: blob: data:"),
            "csp={csp}"
        );
    }
}
