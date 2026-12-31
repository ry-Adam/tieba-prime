/**
 * 助手多模态图片附件处理：支持选图与剪贴板粘贴，自动按长边 1280px 与 0.82 质量压缩为 JPEG，降低上传耗时。
 */

export const MAX_IMAGE_ATTACHMENTS = 4;
export const MAX_IMAGE_DIMENSION = 1280;
export const JPEG_QUALITY = 0.82;
export const MAX_SOURCE_IMAGE_BYTES = 20 * 1024 * 1024;
export const ALLOWED_IMAGE_MIMES = new Set(['image/png', 'image/jpeg', 'image/webp', 'image/gif']);

export interface PendingImageAttachment {
  id: string;
  data_url: string;
  mime_type: string;
  name: string;
  size_bytes: number;
}

export interface AssistantImagePayload {
  data_url: string;
  mime_type?: string;
  name?: string;
}

let seq = 0;
function nextImageId(): string {
  seq += 1;
  return `img-${Date.now().toString(36)}-${seq}`;
}

function readFileAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') resolve(reader.result);
      else reject(new Error('无法读取图片'));
    };
    reader.onerror = () => reject(new Error('读取图片失败'));
    reader.readAsDataURL(file);
  });
}

function loadImageElement(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error('图片解码失败'));
    img.src = src;
  });
}

function estimateBase64Bytes(dataUrl: string): number {
  const idx = dataUrl.indexOf(',');
  if (idx < 0) return dataUrl.length;
  const b64 = dataUrl.slice(idx + 1);
  return Math.floor((b64.length * 3) / 4);
}

/** 用 Canvas 将图片缩放至长边 ≤ 1280px 并压缩为 JPEG（质量 0.82） */
async function compressImageFile(file: File): Promise<{ dataUrl: string; mimeType: string; sizeBytes: number }> {
  const rawUrl = await readFileAsDataUrl(file);
  if (typeof document === 'undefined') {
    return { dataUrl: rawUrl, mimeType: file.type || 'image/jpeg', sizeBytes: file.size };
  }

  try {
    const img = await loadImageElement(rawUrl);
    const srcW = img.naturalWidth || img.width;
    const srcH = img.naturalHeight || img.height;
    if (!srcW || !srcH) {
      return { dataUrl: rawUrl, mimeType: file.type || 'image/jpeg', sizeBytes: file.size };
    }

    const longest = Math.max(srcW, srcH);
    const scale = longest > MAX_IMAGE_DIMENSION ? MAX_IMAGE_DIMENSION / longest : 1;
    const dstW = Math.max(1, Math.round(srcW * scale));
    const dstH = Math.max(1, Math.round(srcH * scale));

    const canvas = document.createElement('canvas');
    canvas.width = dstW;
    canvas.height = dstH;
    const ctx = canvas.getContext('2d');
    if (!ctx) {
      return { dataUrl: rawUrl, mimeType: file.type || 'image/jpeg', sizeBytes: file.size };
    }

    // 透明底 PNG/WebP 转 JPEG 前铺白底，防止变黑
    ctx.fillStyle = '#ffffff';
    ctx.fillRect(0, 0, dstW, dstH);
    ctx.drawImage(img, 0, 0, dstW, dstH);

    const compressed = canvas.toDataURL('image/jpeg', JPEG_QUALITY);
    if (compressed.startsWith('data:image/jpeg;base64,')) {
      return {
        dataUrl: compressed,
        mimeType: 'image/jpeg',
        sizeBytes: estimateBase64Bytes(compressed),
      };
    }
    return { dataUrl: rawUrl, mimeType: file.type || 'image/jpeg', sizeBytes: file.size };
  } catch {
    return { dataUrl: rawUrl, mimeType: file.type || 'image/jpeg', sizeBytes: file.size };
  }
}

export async function processImageFiles(
  files: FileList | File[],
  existingCount: number,
): Promise<{ items: PendingImageAttachment[]; errors: string[] }> {
  const list = Array.from(files);
  const items: PendingImageAttachment[] = [];
  const errors: string[] = [];

  for (const file of list) {
    if (existingCount + items.length >= MAX_IMAGE_ATTACHMENTS) {
      errors.push(`每次提问最多附带 ${MAX_IMAGE_ATTACHMENTS} 张图片`);
      break;
    }
    const mime = (file.type || '').toLowerCase();
    if (!ALLOWED_IMAGE_MIMES.has(mime)) {
      errors.push(`「${file.name || '图片'}」格式暂不支持，请选择 PNG、JPG、WebP 或 GIF 图片`);
      continue;
    }
    if (file.size <= 0 || file.size > MAX_SOURCE_IMAGE_BYTES) {
      errors.push(`「${file.name || '图片'}」体积过大，无法处理`);
      continue;
    }

    try {
      const { dataUrl, mimeType, sizeBytes } = await compressImageFile(file);
      if (!dataUrl.startsWith('data:image/')) {
        errors.push(`「${file.name || '图片'}」内容无效`);
        continue;
      }
      items.push({
        id: nextImageId(),
        data_url: dataUrl,
        mime_type: mimeType,
        name: file.name || `图片_${existingCount + items.length + 1}.jpg`,
        size_bytes: sizeBytes,
      });
    } catch {
      errors.push(`「${file.name || '图片'}」处理失败`);
    }
  }

  return { items, errors };
}

/** 从剪贴板粘贴事件中提取图片文件 */
export function extractClipboardImages(clipboardData: DataTransfer | null): File[] {
  if (!clipboardData) return [];
  const files: File[] = [];
  for (const item of Array.from(clipboardData.items || [])) {
    if (item.kind === 'file' && ALLOWED_IMAGE_MIMES.has((item.type || '').toLowerCase())) {
      const file = item.getAsFile();
      if (file) files.push(file);
    }
  }
  return files;
}

export function toImagePayloads(items: PendingImageAttachment[]): AssistantImagePayload[] {
  return items.map(({ data_url, mime_type, name }) => ({ data_url, mime_type, name }));
}
