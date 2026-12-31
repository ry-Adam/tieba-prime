//! GitHub Releases 版本检查与更新偏好管理（`ry-Adam/tieba-prime`）

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use chrono::Utc;
use reqwest::header::{ACCEPT, LOCATION, USER_AGENT};
use serde::Deserialize;
use tieba_prime_domain::{
    UpdateAssetInfo, UpdateAssetPlatform, UpdateCheckResult, UpdateCheckStatus, UpdatePreferences,
};

pub const DEFAULT_GITHUB_REPO: &str = "ry-Adam/tieba-prime";
pub const DEFAULT_RELEASES_PAGE_URL: &str = "https://github.com/ry-Adam/tieba-prime/releases";
pub const DEFAULT_RELEASE_API_URL: &str =
    "https://api.github.com/repos/ry-Adam/tieba-prime/releases/latest";
pub const DEFAULT_RELEASE_LATEST_WEB_URL: &str =
    "https://github.com/ry-Adam/tieba-prime/releases/latest";

pub const UPDATE_PREFS_SETTING_KEY: &str = "update_preferences";
const UPDATE_CACHE_TTL: Duration = Duration::from_secs(30 * 60);
const UPDATE_HTTP_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
struct CachedUpdateEntry {
    result: UpdateCheckResult,
    expires_at: Instant,
}

fn update_cache() -> &'static Mutex<HashMap<(String, String), CachedUpdateEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, String), CachedUpdateEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn invalidate_update_cache() {
    let mut map = update_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    map.clear();
}

fn get_cached_result(platform: &str, mirror: &str) -> Option<UpdateCheckResult> {
    let now = Instant::now();
    let mut map = update_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let key = (platform.to_string(), mirror.to_string());
    if let Some(entry) = map.get(&key) {
        if entry.expires_at > now {
            let mut res = entry.result.clone();
            res.cached = true;
            return Some(res);
        }
        map.remove(&key);
    }
    None
}

fn put_cached_result(platform: &str, mirror: &str, result: &UpdateCheckResult) {
    let mut map = update_cache()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    map.insert(
        (platform.to_string(), mirror.to_string()),
        CachedUpdateEntry {
            result: result.clone(),
            expires_at: Instant::now() + UPDATE_CACHE_TTL,
        },
    );
}

fn release_api_url() -> String {
    std::env::var("TIEBA_PRIME_UPDATE_API_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASE_API_URL.to_string())
}

fn release_latest_web_url() -> String {
    std::env::var("TIEBA_PRIME_UPDATE_WEB_URL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASE_LATEST_WEB_URL.to_string())
}

/// 规范化平台参数；`auto` 时根据运行环境 `std::env::consts::OS` 自动推断。
pub fn normalize_platform(raw: Option<&str>) -> &'static str {
    let normalized = raw.unwrap_or("auto").trim().to_ascii_lowercase();
    match normalized.as_str() {
        "windows" | "win" | "win32" => "windows",
        "linux" => "linux",
        "macos" | "mac" | "darwin" => "macos",
        "android" => "android",
        "web" => "web",
        _ => match std::env::consts::OS {
            "windows" => "windows",
            "linux" => "linux",
            "macos" => "macos",
            "android" => "android",
            _ => "web",
        },
    }
}

/// 校验并规范化镜像前缀：
/// - 为空时返回 `Ok(None)`
/// - 非空时必须以 `https://` 开头、无空白/控制字符、不含 `@` 凭据段
pub fn validate_mirror_prefix(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(s) = raw else {
        return Ok(None);
    };
    if s.chars().any(|c| c.is_control()) {
        return Err("镜像前缀不能包含空白或控制字符".to_string());
    }
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if !trimmed.starts_with("https://") {
        return Err("镜像前缀必须以 https:// 开头".to_string());
    }
    if trimmed.chars().any(|c| c.is_whitespace()) {
        return Err("镜像前缀不能包含空白或控制字符".to_string());
    }
    if trimmed.contains('@') {
        return Err("镜像前缀不能包含凭据信息".to_string());
    }
    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|_| "镜像前缀不是有效的 HTTPS 地址".to_string())?;
    if parsed.scheme() != "https" || parsed.host_str().is_none_or(|h| h.trim().is_empty()) {
        return Err("镜像前缀缺少有效主机名".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("镜像前缀不能包含凭据信息".to_string());
    }
    let normalized = trimmed.trim_end_matches('/').to_string();
    Ok(Some(normalized))
}

/// 若配置了合法 `mirror_prefix`，仅为 `https://github.com/` 链接拼接镜像前缀，并避免重复斜杠。
pub fn apply_mirror_prefix(url: &str, mirror_prefix: Option<&str>) -> String {
    let Some(prefix) = mirror_prefix
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| !s.is_empty())
    else {
        return url.to_string();
    };
    if url.starts_with("https://github.com/") {
        format!("{prefix}/{url}")
    } else {
        url.to_string()
    }
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedSemver {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Vec<String>,
}

fn parse_semver(raw: &str) -> Option<ParsedSemver> {
    let trimmed = raw.trim();
    let without_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let without_build = without_v.split('+').next().unwrap_or(without_v);
    let (core, pre) = match without_build.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (without_build, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let prerelease = match pre {
        Some(p) if !p.is_empty() => p.split('.').map(|s| s.to_string()).collect(),
        _ => Vec::new(),
    };
    Some(ParsedSemver {
        major,
        minor,
        patch,
        prerelease,
    })
}

/// 严格 SemVer 比对函数：剥离前缀 `v`/`V`，比较 `(major, minor, patch)`；
/// 同主次修订号时正式版大于预发布版（如 `0.2.0 > 0.2.0-beta.1`）。
pub fn compare_semver(a: &str, b: &str) -> Ordering {
    let (Some(pa), Some(pb)) = (parse_semver(a), parse_semver(b)) else {
        return a.trim().cmp(b.trim());
    };
    match (pa.major, pa.minor, pa.patch).cmp(&(pb.major, pb.minor, pb.patch)) {
        Ordering::Equal => match (pa.prerelease.is_empty(), pb.prerelease.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => {
                for (ia, ib) in pa.prerelease.iter().zip(pb.prerelease.iter()) {
                    let ord = match (ia.parse::<u64>(), ib.parse::<u64>()) {
                        (Ok(na), Ok(nb)) => na.cmp(&nb),
                        (Ok(_), Err(_)) => Ordering::Less,
                        (Err(_), Ok(_)) => Ordering::Greater,
                        (Err(_), Err(_)) => ia.cmp(ib),
                    };
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                pa.prerelease.len().cmp(&pb.prerelease.len())
            }
        },
        other => other,
    }
}

pub fn normalize_version_string(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed)
        .to_string()
}

pub fn classify_asset(name: &str) -> UpdateAssetPlatform {
    let lower = name.trim().to_ascii_lowercase();
    if lower.contains("sha256sums") {
        UpdateAssetPlatform::Checksums
    } else if lower.ends_with(".apk") {
        UpdateAssetPlatform::AndroidApk
    } else if lower.ends_with(".exe") && lower.contains("setup") {
        UpdateAssetPlatform::WindowsSetup
    } else if lower.ends_with(".exe") && (lower.contains("portable") || lower.contains("lite")) {
        UpdateAssetPlatform::WindowsPortable
    } else if lower.ends_with(".zip") && lower.contains("win") {
        UpdateAssetPlatform::WindowsZip
    } else if lower.ends_with(".appimage")
        || (lower.contains("lite")
            && lower.contains("linux")
            && (lower.ends_with(".tar.gz") || lower.ends_with(".tgz")))
    {
        UpdateAssetPlatform::LinuxAppImage
    } else if lower.ends_with(".deb") {
        UpdateAssetPlatform::LinuxDeb
    } else if lower.ends_with(".dmg")
        || (lower.contains("lite")
            && (lower.contains("macos") || lower.contains("darwin"))
            && (lower.ends_with(".tar.gz") || lower.ends_with(".tgz")))
    {
        UpdateAssetPlatform::MacosDmg
    } else {
        UpdateAssetPlatform::Other
    }
}

fn asset_matches_arch(name: &str, arch: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    match arch {
        "aarch64" => lower.contains("arm64") || lower.contains("aarch64"),
        "x86_64" => lower.contains("x64") || lower.contains("x86_64") || lower.contains("amd64"),
        "arm" => lower.contains("armv7") || lower.contains("armeabi"),
        _ => false,
    }
}

fn asset_has_explicit_arch(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("arm64")
        || lower.contains("aarch64")
        || lower.contains("x64")
        || lower.contains("x86_64")
        || lower.contains("amd64")
        || lower.contains("armv7")
        || lower.contains("armeabi")
}

pub fn pick_recommended_asset(
    assets: &[UpdateAssetInfo],
    platform: &str,
) -> Option<UpdateAssetInfo> {
    pick_recommended_asset_for_arch(assets, platform, std::env::consts::ARCH)
}

pub fn pick_recommended_asset_for_arch(
    assets: &[UpdateAssetInfo],
    platform: &str,
    arch: &str,
) -> Option<UpdateAssetInfo> {
    let priorities: &[UpdateAssetPlatform] = match platform {
        "windows" => &[
            UpdateAssetPlatform::WindowsSetup,
            UpdateAssetPlatform::WindowsPortable,
            UpdateAssetPlatform::WindowsZip,
        ],
        "linux" => &[
            UpdateAssetPlatform::LinuxAppImage,
            UpdateAssetPlatform::LinuxDeb,
        ],
        "macos" => &[UpdateAssetPlatform::MacosDmg],
        "android" => &[UpdateAssetPlatform::AndroidApk],
        _ => return None,
    };
    for target in priorities {
        let candidates: Vec<&UpdateAssetInfo> =
            assets.iter().filter(|a| a.platform == *target).collect();
        if candidates.is_empty() {
            continue;
        }
        if let Some(found) = candidates.iter().find(|a| asset_matches_arch(&a.name, arch)) {
            return Some((*found).clone());
        }
        if let Some(found) = candidates.iter().find(|a| !asset_has_explicit_arch(&a.name)) {
            return Some((*found).clone());
        }
        return Some(candidates[0].clone());
    }
    None
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

fn build_http_client(follow_redirects: bool) -> Result<reqwest::Client, reqwest::Error> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .timeout(UPDATE_HTTP_TIMEOUT);
    if !follow_redirects {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    builder.build()
}

fn build_no_release_result(current_version: &str, source: &str) -> UpdateCheckResult {
    UpdateCheckResult {
        status: UpdateCheckStatus::NoRelease,
        current_version: current_version.to_string(),
        latest_version: None,
        has_update: false,
        release_name: None,
        release_url: DEFAULT_RELEASES_PAGE_URL.to_string(),
        published_at: None,
        release_notes: None,
        assets: Vec::new(),
        recommended_asset: None,
        checksums_url: None,
        checked_at: Utc::now().to_rfc3339(),
        cached: false,
        source: source.to_string(),
        error: None,
    }
}

fn build_error_result(current_version: &str, source: &str, error: String) -> UpdateCheckResult {
    UpdateCheckResult {
        status: UpdateCheckStatus::Error,
        current_version: current_version.to_string(),
        latest_version: None,
        has_update: false,
        release_name: None,
        release_url: DEFAULT_RELEASES_PAGE_URL.to_string(),
        published_at: None,
        release_notes: None,
        assets: Vec::new(),
        recommended_asset: None,
        checksums_url: None,
        checked_at: Utc::now().to_rfc3339(),
        cached: false,
        source: source.to_string(),
        error: Some(error),
    }
}

fn extract_tag_from_location(location: &str) -> Option<String> {
    let (_, tag_part) = location.split_once("/releases/tag/")?;
    let clean = tag_part
        .split(['?', '#'])
        .next()
        .unwrap_or(tag_part)
        .trim_end_matches('/')
        .trim();
    if clean.is_empty() {
        None
    } else {
        Some(clean.to_string())
    }
}

/// 校验更新镜像前缀 URL 的 DNS 解析结果，拒绝指向私网/回环/链路本地/元数据地址。
pub async fn validate_mirror_prefix_host_public(prefix: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(prefix).map_err(|_| "镜像前缀 URL 格式无效".to_string())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "镜像前缀缺少主机名".to_string())?;
    let port = parsed.port_or_known_default().unwrap_or(443);
    crate::routes::system::resolve_and_validate_public_addrs(host, port)
        .await
        .map(|_| ())
        .map_err(|e| format!("镜像前缀域名校验未通过：{e}"))
}

/// 校验重定向 `Location` 必须指向官方 GitHub 域名，避免伪造标签。
pub(crate) fn is_official_github_location(location: &str) -> bool {
    let trimmed = location.trim();
    if trimmed.starts_with('/') && !trimmed.starts_with("//") {
        return true;
    }
    let Ok(parsed) = reqwest::Url::parse(trimmed) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    let Some(host) = parsed.host_str() else {
        return false;
    };
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "github.com"
            | "www.github.com"
            | "api.github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
    )
}

async fn check_via_redirect(current_version: &str, web_url: &str) -> UpdateCheckResult {
    let client = match build_http_client(false) {
        Ok(c) => c,
        Err(err) => {
            return build_error_result(
                current_version,
                "github_redirect",
                format!("创建更新请求客户端失败：{err}"),
            );
        }
    };
    let resp = match client
        .get(web_url)
        .header(USER_AGENT, format!("tieba-prime/{current_version}"))
        .send()
        .await
    {
        Ok(r) => r,
        Err(err) => {
            return build_error_result(
                current_version,
                "github_redirect",
                format!("检查更新重定向失败：{err}"),
            );
        }
    };
    if resp.status().as_u16() == 404 {
        return build_no_release_result(current_version, "github_redirect");
    }
    if resp.status().is_redirection() {
        let Some(location) = resp.headers().get(LOCATION).and_then(|v| v.to_str().ok()) else {
            return build_no_release_result(current_version, "github_redirect");
        };
        if !is_official_github_location(location) {
            tracing::warn!(location = %location, "拒绝非官方 GitHub 域名的更新重定向");
            return build_error_result(
                current_version,
                "github_redirect",
                "更新检查重定向目标不是官方 GitHub 域名".to_string(),
            );
        }
        let Some(tag) = extract_tag_from_location(location) else {
            return build_no_release_result(current_version, "github_redirect");
        };
        let latest_version = normalize_version_string(&tag);
        let has_update = compare_semver(&latest_version, current_version) == Ordering::Greater;
        let release_url = format!("{DEFAULT_RELEASES_PAGE_URL}/tag/{tag}");
        return UpdateCheckResult {
            status: if has_update {
                UpdateCheckStatus::UpdateAvailable
            } else {
                UpdateCheckStatus::UpToDate
            },
            current_version: current_version.to_string(),
            latest_version: Some(latest_version),
            has_update,
            release_name: Some(tag),
            release_url,
            published_at: None,
            release_notes: None,
            assets: Vec::new(),
            recommended_asset: None,
            checksums_url: None,
            checked_at: Utc::now().to_rfc3339(),
            cached: false,
            source: "github_redirect".to_string(),
            error: None,
        };
    }
    build_error_result(
        current_version,
        "github_redirect",
        format!("检查更新失败（HTTP {}）", resp.status().as_u16()),
    )
}

pub async fn check_for_updates(
    current_version: &str,
    platform_raw: Option<&str>,
    force: bool,
    prefs: &UpdatePreferences,
) -> UpdateCheckResult {
    check_for_updates_with_arch(current_version, platform_raw, None, force, prefs).await
}

pub async fn check_for_updates_with_arch(
    current_version: &str,
    platform_raw: Option<&str>,
    arch_raw: Option<&str>,
    force: bool,
    prefs: &UpdatePreferences,
) -> UpdateCheckResult {
    let platform = normalize_platform(platform_raw);
    let arch = arch_raw
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(std::env::consts::ARCH);
    let mirror = prefs
        .mirror_prefix
        .as_deref()
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| !s.is_empty());
    let mirror_key = mirror.unwrap_or("");
    let cache_key = format!("{platform}:{arch}");

    if !force
        && let Some(cached) = get_cached_result(&cache_key, mirror_key)
    {
        return cached;
    }

    if let Some(prefix) = mirror
        && let Err(msg) = validate_mirror_prefix_host_public(prefix).await
    {
        return build_error_result(current_version, "mirror_validation", msg);
    }

    let api_url = release_api_url();
    let web_url = release_latest_web_url();
    let result =
        fetch_latest_release(current_version, platform, arch, mirror, &api_url, &web_url).await;

    if result.status != UpdateCheckStatus::Error {
        put_cached_result(&cache_key, mirror_key, &result);
    }
    result
}

async fn fetch_latest_release(
    current_version: &str,
    platform: &str,
    arch: &str,
    mirror_prefix: Option<&str>,
    api_url: &str,
    web_url: &str,
) -> UpdateCheckResult {
    let client = match build_http_client(true) {
        Ok(c) => c,
        Err(err) => {
            return build_error_result(
                current_version,
                "github_api",
                format!("创建更新请求客户端失败：{err}"),
            );
        }
    };

    let resp = match client
        .get(api_url)
        .header(USER_AGENT, format!("tieba-prime/{current_version}"))
        .header(ACCEPT, "application/vnd.github+json")
        .send()
        .await
    {
        Ok(r) => r,
        Err(err) => {
            return build_error_result(
                current_version,
                "github_api",
                format!("连接 GitHub Releases 失败：{err}"),
            );
        }
    };

    let status = resp.status().as_u16();
    if status == 404 {
        return build_no_release_result(current_version, "github_api");
    }
    if status == 403 || status == 429 {
        return check_via_redirect(current_version, web_url).await;
    }
    if !resp.status().is_success() {
        return build_error_result(
            current_version,
            "github_api",
            format!("检查更新失败（HTTP {status}）"),
        );
    }

    let release: GithubRelease = match resp.json().await {
        Ok(r) => r,
        Err(err) => {
            return build_error_result(
                current_version,
                "github_api",
                format!("解析版本信息失败：{err}"),
            );
        }
    };

    let latest_version = normalize_version_string(&release.tag_name);
    let has_update = compare_semver(&latest_version, current_version) == Ordering::Greater;
    let release_url = release
        .html_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("{DEFAULT_RELEASES_PAGE_URL}/tag/{}", release.tag_name));

    let mut checksums_url: Option<String> = None;
    let assets: Vec<UpdateAssetInfo> = release
        .assets
        .into_iter()
        .map(|a| {
            let asset_platform = classify_asset(&a.name);
            let download_url = apply_mirror_prefix(&a.browser_download_url, mirror_prefix);
            if asset_platform == UpdateAssetPlatform::Checksums && checksums_url.is_none() {
                checksums_url = Some(download_url.clone());
            }
            UpdateAssetInfo {
                name: a.name,
                size: a.size,
                download_url,
                platform: asset_platform,
            }
        })
        .collect();

    let recommended_asset = pick_recommended_asset_for_arch(&assets, platform, arch);

    UpdateCheckResult {
        status: if has_update {
            UpdateCheckStatus::UpdateAvailable
        } else {
            UpdateCheckStatus::UpToDate
        },
        current_version: current_version.to_string(),
        latest_version: Some(latest_version),
        has_update,
        release_name: release.name.filter(|s| !s.trim().is_empty()),
        release_url,
        published_at: release.published_at.filter(|s| !s.trim().is_empty()),
        release_notes: release.body,
        assets,
        recommended_asset,
        checksums_url,
        checked_at: Utc::now().to_rfc3339(),
        cached: false,
        source: "github_api".to_string(),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, http::StatusCode, response::IntoResponse, routing::get};

    #[test]
    fn compare_semver_handles_prefix_and_prerelease() {
        assert_eq!(compare_semver("v0.2.0", "0.1.9"), Ordering::Greater);
        assert_eq!(compare_semver("V1.0.0", "1.0.0"), Ordering::Equal);
        assert_eq!(compare_semver("0.2.0", "0.2.0-beta.1"), Ordering::Greater);
        assert_eq!(
            compare_semver("0.2.0-alpha.2", "0.2.0-alpha.10"),
            Ordering::Less
        );
        assert_eq!(compare_semver("0.1.0", "0.1.1"), Ordering::Less);
        assert_eq!(compare_semver("0.10.0", "0.2.0"), Ordering::Greater);
    }

    #[test]
    fn classify_and_recommend_assets() {
        let assets = vec![
            UpdateAssetInfo {
                name: "TiebaPrime-Setup.exe".to_string(),
                size: 100,
                download_url: "https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/TiebaPrime-Setup.exe".to_string(),
                platform: classify_asset("TiebaPrime-Setup.exe"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-Portable.exe".to_string(),
                size: 90,
                download_url: "https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/TiebaPrime-Portable.exe".to_string(),
                platform: classify_asset("TiebaPrime-Portable.exe"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-0.2.0-win.zip".to_string(),
                size: 95,
                download_url: "https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/TiebaPrime-0.2.0-win.zip".to_string(),
                platform: classify_asset("TiebaPrime-0.2.0-win.zip"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-0.2.0-x86_64.AppImage".to_string(),
                size: 80,
                download_url: "https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/TiebaPrime-0.2.0-x86_64.AppImage".to_string(),
                platform: classify_asset("TiebaPrime-0.2.0-x86_64.AppImage"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-0.2.0-amd64.deb".to_string(),
                size: 70,
                download_url: "https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/TiebaPrime-0.2.0-amd64.deb".to_string(),
                platform: classify_asset("TiebaPrime-0.2.0-amd64.deb"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-0.2.0-arm64.dmg".to_string(),
                size: 110,
                download_url: "https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/TiebaPrime-0.2.0-arm64.dmg".to_string(),
                platform: classify_asset("TiebaPrime-0.2.0-arm64.dmg"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-arm64.apk".to_string(),
                size: 40,
                download_url: "https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/TiebaPrime-arm64.apk".to_string(),
                platform: classify_asset("TiebaPrime-arm64.apk"),
            },
            UpdateAssetInfo {
                name: "SHA256SUMS.txt".to_string(),
                size: 1,
                download_url: "https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/SHA256SUMS.txt".to_string(),
                platform: classify_asset("SHA256SUMS.txt"),
            },
        ];

        assert_eq!(assets[0].platform, UpdateAssetPlatform::WindowsSetup);
        assert_eq!(assets[1].platform, UpdateAssetPlatform::WindowsPortable);
        assert_eq!(assets[2].platform, UpdateAssetPlatform::WindowsZip);
        assert_eq!(assets[3].platform, UpdateAssetPlatform::LinuxAppImage);
        assert_eq!(assets[4].platform, UpdateAssetPlatform::LinuxDeb);
        assert_eq!(assets[5].platform, UpdateAssetPlatform::MacosDmg);
        assert_eq!(assets[6].platform, UpdateAssetPlatform::AndroidApk);
        assert_eq!(assets[7].platform, UpdateAssetPlatform::Checksums);

        assert_eq!(
            pick_recommended_asset(&assets, "windows").unwrap().platform,
            UpdateAssetPlatform::WindowsSetup
        );
        assert_eq!(
            pick_recommended_asset(&assets, "linux").unwrap().platform,
            UpdateAssetPlatform::LinuxAppImage
        );
        assert_eq!(
            pick_recommended_asset(&assets, "macos").unwrap().platform,
            UpdateAssetPlatform::MacosDmg
        );
        assert_eq!(
            pick_recommended_asset(&assets, "android").unwrap().platform,
            UpdateAssetPlatform::AndroidApk
        );
        assert!(pick_recommended_asset(&assets, "web").is_none());
    }

    #[test]
    fn mirror_prefix_validation_and_join() {
        assert_eq!(validate_mirror_prefix(None).unwrap(), None);
        assert_eq!(validate_mirror_prefix(Some("   ")).unwrap(), None);
        assert_eq!(
            validate_mirror_prefix(Some("https://ghproxy.example.com/")).unwrap(),
            Some("https://ghproxy.example.com".to_string())
        );
        assert!(validate_mirror_prefix(Some("http://ghproxy.example.com/")).is_err());
        assert!(validate_mirror_prefix(Some("https://user:pass@ghproxy.example.com/")).is_err());
        assert!(validate_mirror_prefix(Some("https://ghproxy.example.com/ bad")).is_err());
        assert!(validate_mirror_prefix(Some("https://ghproxy.example.com/\n")).is_err());

        let orig = "https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/app.apk";
        assert_eq!(
            apply_mirror_prefix(orig, Some("https://ghproxy.example.com/")),
            "https://ghproxy.example.com/https://github.com/ry-Adam/tieba-prime/releases/download/v0.2.0/app.apk"
        );
        let non_gh = "https://example.com/other.apk";
        assert_eq!(
            apply_mirror_prefix(non_gh, Some("https://ghproxy.example.com/")),
            non_gh
        );
    }

    #[test]
    fn pick_recommended_asset_prefers_matching_architecture() {
        let assets = vec![
            UpdateAssetInfo {
                name: "TiebaPrime-0.2.0-win-arm64-Setup.exe".to_string(),
                size: 100,
                download_url: "https://example.com/win-arm64".to_string(),
                platform: classify_asset("TiebaPrime-0.2.0-win-arm64-Setup.exe"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-0.2.0-win-x64-Setup.exe".to_string(),
                size: 100,
                download_url: "https://example.com/win-x64".to_string(),
                platform: classify_asset("TiebaPrime-0.2.0-win-x64-Setup.exe"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-0.2.0-linux-arm64.AppImage".to_string(),
                size: 100,
                download_url: "https://example.com/linux-arm64".to_string(),
                platform: classify_asset("TiebaPrime-0.2.0-linux-arm64.AppImage"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-0.2.0-linux-x64.AppImage".to_string(),
                size: 100,
                download_url: "https://example.com/linux-x64".to_string(),
                platform: classify_asset("TiebaPrime-0.2.0-linux-x64.AppImage"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-0.2.0-android-arm64.apk".to_string(),
                size: 100,
                download_url: "https://example.com/android-arm64".to_string(),
                platform: classify_asset("TiebaPrime-0.2.0-android-arm64.apk"),
            },
            UpdateAssetInfo {
                name: "TiebaPrime-0.2.0-android-armv7.apk".to_string(),
                size: 100,
                download_url: "https://example.com/android-armv7".to_string(),
                platform: classify_asset("TiebaPrime-0.2.0-android-armv7.apk"),
            },
        ];

        assert_eq!(
            pick_recommended_asset_for_arch(&assets, "windows", "x86_64")
                .unwrap()
                .name,
            "TiebaPrime-0.2.0-win-x64-Setup.exe"
        );
        assert_eq!(
            pick_recommended_asset_for_arch(&assets, "windows", "aarch64")
                .unwrap()
                .name,
            "TiebaPrime-0.2.0-win-arm64-Setup.exe"
        );
        assert_eq!(
            pick_recommended_asset_for_arch(&assets, "linux", "aarch64")
                .unwrap()
                .name,
            "TiebaPrime-0.2.0-linux-arm64.AppImage"
        );
        assert_eq!(
            pick_recommended_asset_for_arch(&assets, "android", "arm")
                .unwrap()
                .name,
            "TiebaPrime-0.2.0-android-armv7.apk"
        );
    }

    #[tokio::test]
    async fn fetch_latest_release_handles_404_and_429_redirect_fallback() {
        let app = Router::new()
            .route("/404", get(|| async { StatusCode::NOT_FOUND }))
            .route("/429", get(|| async { StatusCode::TOO_MANY_REQUESTS }))
            .route(
                "/latest-redirect",
                get(|| async {
                    (
                        StatusCode::FOUND,
                        [(
                            LOCATION,
                            "https://github.com/ry-Adam/tieba-prime/releases/tag/v0.3.0",
                        )],
                    )
                        .into_response()
                }),
            )
            .route(
                "/ok",
                get(|| async {
                    axum::Json(serde_json::json!({
                        "tag_name": "v0.4.0",
                        "name": "Release 0.4.0",
                        "html_url": "https://github.com/ry-Adam/tieba-prime/releases/tag/v0.4.0",
                        "published_at": "2026-12-30T00:00:00Z",
                        "body": "demo release notes",
                        "assets": [
                            {
                                "name": "TiebaPrime-0.4.0-x86_64.AppImage",
                                "size": 12345,
                                "browser_download_url": "https://github.com/ry-Adam/tieba-prime/releases/download/v0.4.0/TiebaPrime-0.4.0-x86_64.AppImage"
                            },
                            {
                                "name": "SHA256SUMS.txt",
                                "size": 128,
                                "browser_download_url": "https://github.com/ry-Adam/tieba-prime/releases/download/v0.4.0/SHA256SUMS.txt"
                            }
                        ]
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let no_rel = fetch_latest_release(
            "0.1.0",
            "linux",
            "x86_64",
            None,
            &format!("http://{addr}/404"),
            &format!("http://{addr}/latest-redirect"),
        )
        .await;
        assert_eq!(no_rel.status, UpdateCheckStatus::NoRelease);
        assert!(!no_rel.has_update);
        assert_eq!(no_rel.release_url, DEFAULT_RELEASES_PAGE_URL);
        assert!(no_rel.error.is_none());

        let via_redir = fetch_latest_release(
            "0.1.0",
            "linux",
            "x86_64",
            None,
            &format!("http://{addr}/429"),
            &format!("http://{addr}/latest-redirect"),
        )
        .await;
        assert_eq!(via_redir.status, UpdateCheckStatus::UpdateAvailable);
        assert!(via_redir.has_update);
        assert_eq!(via_redir.latest_version.as_deref(), Some("0.3.0"));
        assert_eq!(via_redir.source, "github_redirect");

        let ok_res = fetch_latest_release(
            "0.1.0",
            "linux",
            "x86_64",
            Some("https://ghproxy.example.com/"),
            &format!("http://{addr}/ok"),
            &format!("http://{addr}/latest-redirect"),
        )
        .await;
        assert_eq!(ok_res.status, UpdateCheckStatus::UpdateAvailable);
        assert!(ok_res.has_update);
        assert_eq!(ok_res.latest_version.as_deref(), Some("0.4.0"));
        assert_eq!(
            ok_res.recommended_asset.as_ref().unwrap().platform,
            UpdateAssetPlatform::LinuxAppImage
        );
        assert!(
            ok_res
                .checksums_url
                .as_deref()
                .unwrap()
                .starts_with("https://ghproxy.example.com/https://github.com/")
        );

        server.abort();
    }

    #[test]
    fn redirect_location_allows_only_official_github_hosts() {
        assert!(is_official_github_location(
            "https://github.com/ry-Adam/tieba-prime/releases/tag/v1.0.0"
        ));
        assert!(is_official_github_location(
            "/ry-Adam/tieba-prime/releases/tag/v1.0.0"
        ));
        assert!(!is_official_github_location("http://github.com/ry-Adam/tieba-prime/releases/tag/v1.0.0"));
        assert!(!is_official_github_location("https://evil.example.com/releases/tag/v9.9.9"));
        assert!(!is_official_github_location("//evil.example.com/releases/tag/v9.9.9"));
    }
}
