//! 多模态图片校验、尺寸压缩与贴吧站内图片安全拉取

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;

use crate::EngineError;

use super::LlmImagePart;

/// 贴吧助手图片单张最大下载体积（6 MiB）
pub const ASSISTANT_IMAGE_MAX_BYTES: usize = 6 * 1024 * 1024;
/// 超过该体积或单边超过 1280px 时触发纯 Rust 缩放转 JPEG 压缩，避免撑爆模型上下文
pub const ASSISTANT_IMAGE_PASSTHROUGH_BYTES: usize = 800 * 1024;
/// 多模态图片压缩后的长边像素上限
pub const ASSISTANT_IMAGE_MAX_EDGE: u32 = 1280;
/// 单次最多携带图片数
pub const ASSISTANT_MAX_IMAGES: usize = 4;

/// 严格校验贴吧官方图床 URL 白名单（统一收口至 `qr::validate_tieba_image_url`，禁 `.bcebos.com` 与宽泛 `.baidu.com`，防 SSRF）
pub fn is_allowed_tieba_image_url(url: &str) -> bool {
    crate::qr::validate_tieba_image_url(url).is_ok()
}

/// 将原始图片字节流安全编码为模型可消费的 `LlmImagePart`：
/// - 始终解码并校验图片完整性与尺寸上限（即使体积 <= 800 KiB 也不放过损坏图片或超大图）；
/// - 体积 <= 800 KiB 且长边 <= 1280px 时保留原字节编码；
/// - 否则按长边 <= 1280px 等比缩放并以质量 82% 重编码为 JPEG，控制上下文开销。
pub fn prepare_image_part_from_bytes(bytes: &[u8]) -> Result<LlmImagePart, EngineError> {
    if bytes.is_empty() {
        return Err(EngineError::InvalidInput("图片内容为空".to_string()));
    }
    if bytes.len() > ASSISTANT_IMAGE_MAX_BYTES {
        return Err(EngineError::InvalidInput("单张图片体积超过 6MB 上限".to_string()));
    }
    let Some(mime_type) = crate::qr::detect_tieba_image_mime(bytes) else {
        return Err(EngineError::InvalidInput(
            "不支持的图片格式（仅支持 PNG/JPEG/WebP/GIF）".to_string(),
        ));
    };

    let format = image::guess_format(bytes)
        .map_err(|_| EngineError::InvalidInput("无法识别图片格式".to_string()))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(crate::qr::MAX_IMAGE_DIM);
    limits.max_image_height = Some(crate::qr::MAX_IMAGE_DIM);
    limits.max_alloc = Some(crate::qr::MAX_IMAGE_ALLOC_BYTES);

    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes));
    reader.set_format(format);
    reader.limits(limits);
    let img = reader
        .decode()
        .map_err(|_| EngineError::InvalidInput("图片解码失败或超出尺寸限制".to_string()))?;

    let needs_resize =
        img.width() > ASSISTANT_IMAGE_MAX_EDGE || img.height() > ASSISTANT_IMAGE_MAX_EDGE;
    if bytes.len() <= ASSISTANT_IMAGE_PASSTHROUGH_BYTES && !needs_resize {
        return Ok(LlmImagePart {
            mime_type: mime_type.to_string(),
            data_base64: BASE64.encode(bytes),
        });
    }

    let resized = if needs_resize {
        img.resize(
            ASSISTANT_IMAGE_MAX_EDGE,
            ASSISTANT_IMAGE_MAX_EDGE,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };

    let rgb = resized.to_rgb8();
    let mut out = Vec::new();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82);
    encoder
        .encode(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|_| EngineError::InvalidInput("图片压缩编码失败".to_string()))?;

    Ok(LlmImagePart {
        mime_type: "image/jpeg".to_string(),
        data_base64: BASE64.encode(&out),
    })
}

/// 校验并解析用户上传的 `data:image/(png|jpeg|jpg|webp|gif);base64,...` 图片输入
pub fn parse_data_url_image(
    input: &tieba_prime_domain::AssistantImageInput,
) -> Result<(LlmImagePart, tieba_prime_domain::AssistantImageAttachment), EngineError> {
    let raw = input.data_url.trim();
    let Some(rest) = raw.strip_prefix("data:") else {
        return Err(EngineError::InvalidInput(
            "图片数据格式无效，需以 data:image/...;base64, 开头".to_string(),
        ));
    };
    let Some((meta, b64_part)) = rest.split_once(";base64,") else {
        return Err(EngineError::InvalidInput(
            "图片数据缺少 base64 编码标记".to_string(),
        ));
    };
    let normalized_mime = match meta.trim().to_ascii_lowercase().as_str() {
        "image/png" => "image/png",
        "image/jpeg" | "image/jpg" => "image/jpeg",
        "image/webp" => "image/webp",
        "image/gif" => "image/gif",
        _ => {
            return Err(EngineError::InvalidInput(
                "仅支持 PNG、JPEG、WebP 或 GIF 格式图片".to_string(),
            ));
        }
    };
    // 粗检编码长度（6MB 原图 base64 约 8MB）
    if b64_part.len() > 8 * 1024 * 1024 {
        return Err(EngineError::InvalidInput(
            "单张图片体积超过 6MB 上限".to_string(),
        ));
    }
    let decoded = BASE64
        .decode(b64_part.trim())
        .map_err(|_| EngineError::InvalidInput("图片 base64 解码失败".to_string()))?;
    let part = prepare_image_part_from_bytes(&decoded)?;
    let attachment = tieba_prime_domain::AssistantImageAttachment {
        data_url: format!("data:{};base64,{}", part.mime_type, part.data_base64),
        mime_type: Some(
            input
                .mime_type
                .clone()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| normalized_mime.to_string()),
        ),
        name: input.name.clone().filter(|s| !s.trim().is_empty()),
    };
    Ok((part, attachment))
}

/// 批量拉取白名单内的贴吧官方图床图片（单图上限 6MB、超时 10s、自动按 1280px/JPEG82 压缩），
/// 同时返回加载成功的图片片段与跳过的失败说明。
pub async fn fetch_tieba_images_compressed(
    urls: &[String],
    max_images: usize,
) -> (Vec<LlmImagePart>, Vec<String>) {
    let limit = max_images.min(ASSISTANT_MAX_IMAGES);
    if limit == 0 {
        return (Vec::new(), Vec::new());
    }
    let mut parts = Vec::with_capacity(urls.len().min(limit));
    let mut errors = Vec::new();
    for url in urls {
        if parts.len() >= limit {
            break;
        }
        let trimmed = url.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Err(err) = crate::qr::validate_tieba_image_url(trimmed) {
            errors.push(format!("已拦截非允许图床地址：{err}"));
            continue;
        }
        let buf = match crate::qr::fetch_safe_tieba_image_bytes(
            trimmed,
            ASSISTANT_IMAGE_MAX_BYTES,
            Duration::from_secs(10),
        )
        .await
        {
            Ok(b) if !b.is_empty() => b,
            Ok(_) => {
                errors.push("图片内容为空，已跳过".to_string());
                continue;
            }
            Err(err) => {
                tracing::debug!(error = %err, "安全拉取贴吧图片失败，已跳过");
                errors.push(format!("拉取图片失败：{err}"));
                continue;
            }
        };
        match prepare_image_part_from_bytes(&buf) {
            Ok(part) => parts.push(part),
            Err(err) => errors.push(format!("图片处理失败：{err}")),
        }
    }
    (parts, errors)
}

/// 拉取白名单内的贴吧官方图床图片并编码为多模态输入片段（统一走 DNS 固定 + HTTPS 规范化 + 禁重定向，超限或失败图片静默跳过）
pub async fn fetch_tieba_images_as_parts(
    urls: &[String],
    max_images: usize,
    max_bytes: usize,
) -> Vec<LlmImagePart> {
    if max_images == 0 || max_bytes == 0 {
        return Vec::new();
    }
    let mut parts = Vec::with_capacity(urls.len().min(max_images));
    for url in urls {
        if parts.len() >= max_images {
            break;
        }
        let buf = match crate::qr::fetch_safe_tieba_image_bytes(
            url,
            max_bytes,
            Duration::from_secs(8),
        )
        .await
        {
            Ok(b) if !b.is_empty() => b,
            Ok(_) => continue,
            Err(err) => {
                tracing::debug!(error = %err, "安全拉取贴吧图片失败，已跳过");
                continue;
            }
        };
        let Some(mime_type) = crate::qr::detect_tieba_image_mime(&buf) else {
            continue;
        };
        parts.push(LlmImagePart {
            mime_type: mime_type.to_string(),
            data_base64: BASE64.encode(&buf),
        });
    }
    parts
}

