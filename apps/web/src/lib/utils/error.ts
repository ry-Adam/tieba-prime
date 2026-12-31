/** 去掉「点赞失败：点赞失败，请稍后重试」这类层层包裹后重复的前缀 */
export function collapseRepeats(text: string): string {
  let out = text.trim();
  for (;;) {
    const next = out.replace(/^(.{2,30}?)[：:]\s*(?=\1)/, '');
    if (next === out) return out;
    out = next;
  }
}

/** 将百度常见错误码（如 3280005）翻译成自然友好的中文提示 */
export function friendlyErrorMessage(raw: string): string {
  if (/3280005/.test(raw)) return '新帖同步中，请稍后几秒再点赞';
  return raw;
}

/**
 * 操作失败的统一提示：「点赞失败：连接不上服务…」。
 * 原始说明里已经讲清是什么失败时不再重复加前缀；请求被主动作废时返回空串，提示层会忽略。
 */
export function formatActionError(prefix: string, err: unknown): string {
  if (err && typeof err === 'object' && 'code' in err && err.code === 'cancelled') return '';
  const raw = typeof err === 'string' ? err : err instanceof Error ? err.message : '';
  const message = friendlyErrorMessage(collapseRepeats(raw));
  if (!message) return `${prefix}，请稍后重试`;
  if (message.includes(prefix) || /^[^，。：:]{0,16}失败/.test(message)) return message;
  return `${prefix}：${message}`;
}
