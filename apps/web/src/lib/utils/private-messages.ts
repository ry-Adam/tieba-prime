import type { PrivateMessageItem, PrivateMessageKind, PrivateMessageMedia } from '../types';

export interface PrivateMessageImagePair {
  thumbUrl: string | null;
  fullUrl: string | null;
}

export interface PrivateMessageGuardState {
  activePeerUid: number | null;
  latestSeq: number;
}

export interface PrivateMessageGuardToken {
  targetUid: number;
  seq: number;
}

/**
 * 防竞态守卫：只有当前激活的联系人与请求序号同时匹配时，才允许把异步响应写回界面，
 * 避免快速切换联系人时旧请求覆盖新会话造成串话。
 */
export function shouldApplyPrivateMessageResult(
  state: PrivateMessageGuardState,
  token: PrivateMessageGuardToken,
): boolean {
  return (
    state.activePeerUid !== null &&
    state.activePeerUid === token.targetUid &&
    state.latestSeq === token.seq
  );
}

/** 生成按账号隔离的联系人私信缓存键 */
export function privateMessageCacheKey(accountId: string, peerUid: number): string {
  return `${accountId}::${peerUid}`;
}

/**
 * 解析消息的展示类型。优先信任后端返回的 `kind`，对历史缓存里缺少 `kind` 的消息做安全兜底推断。
 */
export function resolvePrivateMessageKind(
  msg: Partial<Pick<PrivateMessageItem, 'kind' | 'msg_type' | 'content' | 'image_url' | 'media'>>,
): PrivateMessageKind {
  if (msg.kind && msg.kind !== 'text') return msg.kind;
  const media = msg.media;
  if (media?.tid || (media?.fid && media?.forum_name)) return 'thread_share';
  if (media?.duration_sec && msg.msg_type === 5) return 'video';
  if (media?.duration_sec && (msg.msg_type === 3 || msg.content?.startsWith('[语音'))) return 'voice';
  if (msg.image_url || media?.thumb_url || media?.url) {
    if (msg.msg_type === 4) return 'sticker';
    if (msg.msg_type === 5) return 'video';
    return 'image';
  }
  const text = (msg.content ?? '').trim();
  if (text.includes('撤回了一条消息')) return 'recall';
  if (msg.msg_type === 100 || msg.msg_type === 7) return 'system';
  if (text === '[暂不支持的消息类型]') return 'unknown';
  return msg.kind ?? 'text';
}

/** 提取私信图片的缩略图与大图地址 */
export function privateMessageImageUrls(
  msg: Partial<Pick<PrivateMessageItem, 'image_url' | 'media'>>,
): PrivateMessageImagePair {
  const thumb = msg.media?.thumb_url?.trim() || msg.image_url?.trim() || msg.media?.url?.trim() || null;
  const full = msg.media?.url?.trim() || msg.image_url?.trim() || msg.media?.thumb_url?.trim() || null;
  return { thumbUrl: thumb, fullUrl: full };
}

/**
 * 根据图片原始宽高计算自适应容器样式，避免加载抖动。
 */
export function privateMessageAspectStyle(
  media: Partial<Pick<PrivateMessageMedia, 'width' | 'height'>> | null | undefined,
  maxWidth = 220,
  maxHeight = 280,
): string {
  const w = media?.width;
  const h = media?.height;
  if (!w || !h || w <= 0 || h <= 0) return '';
  const scale = Math.min(maxWidth / w, maxHeight / h, 1);
  const displayW = Math.max(64, Math.round(w * scale));
  const displayH = Math.max(48, Math.round(h * scale));
  return `width:${displayW}px;aspect-ratio:${w}/${h};max-height:${displayH}px`;
}

/** 生成用于会话列表预览或无障碍标签的简洁摘要 */
export function privateMessageSummary(
  msg: Partial<Pick<PrivateMessageItem, 'kind' | 'msg_type' | 'content' | 'image_url' | 'media'>>,
): string {
  const kind = resolvePrivateMessageKind(msg);
  switch (kind) {
    case 'image':
      return '[图片]';
    case 'sticker':
      return msg.media?.label?.trim() || '[表情]';
    case 'thread_share':
      return msg.media?.title?.trim() ? `[分享] ${msg.media.title.trim()}` : '[分享]';
    case 'voice':
      return msg.media?.duration_sec ? `[语音 ${msg.media.duration_sec}"]` : '[语音]';
    case 'video':
      return msg.media?.duration_sec ? `[视频 ${msg.media.duration_sec}"]` : '[视频]';
    case 'recall':
      return msg.content?.trim() || '对方撤回了一条消息';
    case 'system':
      return msg.content?.trim() || '[系统消息]';
    case 'unknown':
      return msg.content?.trim() && msg.content.trim() !== '[暂不支持的消息类型]'
        ? msg.content.trim()
        : '[卡片/系统消息]';
    default:
      return msg.content?.trim() || '';
  }
}

/** 格式化语音/视频秒数 */
export function formatMediaDuration(seconds: number | null | undefined): string {
  if (!seconds || !Number.isFinite(seconds) || seconds <= 0) return '';
  const s = Math.round(seconds);
  if (s < 60) return `${s}"`;
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return `${m}:${String(rem).padStart(2, '0')}`;
}
