export type CookieFormat = 'empty' | 'json' | 'cookie_line' | 'bare';

export interface ParsedCookieCredentials {
  bduss: string;
  stoken: string;
  hasBduss: boolean;
  hasStoken: boolean;
  usedBfess: boolean;
  format: CookieFormat;
}

const stripQuotes = (value: string): string => {
  const trimmed = value.trim();
  if (trimmed.length >= 2 && ((trimmed.startsWith('"') && trimmed.endsWith('"')) || (trimmed.startsWith("'") && trimmed.endsWith("'")))) {
    return trimmed.slice(1, -1).trim();
  }
  return trimmed;
};

const emptyResult = (): ParsedCookieCredentials => ({
  bduss: '',
  stoken: '',
  hasBduss: false,
  hasStoken: false,
  usedBfess: false,
  format: 'empty',
});

function buildFromMap(map: Map<string, string>, format: Exclude<CookieFormat, 'empty' | 'bare'>): ParsedCookieCredentials {
  const directBduss = map.get('BDUSS') ?? '';
  const bfessBduss = map.get('BDUSS_BFESS') ?? '';
  const bduss = directBduss || bfessBduss;
  const stoken = map.get('STOKEN') || map.get('STOKEN_BFESS') || '';
  return {
    bduss,
    stoken,
    hasBduss: bduss.length > 0,
    hasStoken: stoken.length > 0,
    usedBfess: !directBduss && bfessBduss.length > 0,
    format,
  };
}

function tryParseJson(raw: string): Map<string, string> | null {
  if (!(raw.startsWith('[') || raw.startsWith('{'))) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    const map = new Map<string, string>();
    if (Array.isArray(parsed)) {
      for (const item of parsed) {
        if (item && typeof item === 'object') {
          const rec = item as { name?: unknown; key?: unknown; value?: unknown };
          const name = typeof rec.name === 'string' ? rec.name : typeof rec.key === 'string' ? rec.key : '';
          const value = typeof rec.value === 'string' ? rec.value : '';
          if (name.trim() && value.trim()) map.set(name.trim().toUpperCase(), stripQuotes(value));
        }
      }
      return map.size > 0 ? map : null;
    }
    if (parsed && typeof parsed === 'object') {
      for (const [k, v] of Object.entries(parsed as Record<string, unknown>)) {
        if (typeof v === 'string' && v.trim()) map.set(k.trim().toUpperCase(), stripQuotes(v));
      }
      return map.size > 0 ? map : null;
    }
  } catch {
    return null;
  }
  return null;
}

/**
 * 从浏览器 Cookie 请求头、document.cookie、JSON 数组或裸 BDUSS 中安全提取登录凭据。
 * 仅在本地拆分字段，不记录或回显原始凭据内容。
 */
export function parseCookieCredentials(raw: string): ParsedCookieCredentials {
  const cleaned = raw.trim();
  if (!cleaned) return emptyResult();

  const jsonMap = tryParseJson(cleaned);
  if (jsonMap) {
    const result = buildFromMap(jsonMap, 'json');
    if (result.hasBduss || result.hasStoken) return result;
  }

  // 支持整行 HTTP 请求头（如 "Cookie: BDUSS=...; STOKEN=..."）及多行粘贴
  const withoutHeader = cleaned.replace(/^cookie\s*:\s*/i, '');
  const unwrapped = stripQuotes(withoutHeader);
  const parts = unwrapped.split(/[;\r\n]+/);
  const kvMap = new Map<string, string>();

  for (const part of parts) {
    const entry = part.trim();
    if (!entry) continue;
    const eq = entry.indexOf('=');
    if (eq <= 0) continue;
    const key = entry.slice(0, eq).trim().toUpperCase();
    const val = stripQuotes(entry.slice(eq + 1));
    if (key && val) kvMap.set(key, val);
  }

  if (kvMap.has('BDUSS') || kvMap.has('BDUSS_BFESS') || kvMap.has('STOKEN') || kvMap.has('STOKEN_BFESS')) {
    return buildFromMap(kvMap, 'cookie_line');
  }

  // 没有可识别的键值对时，仅当符合合法裸 BDUSS 形态（无内部 "="、足够长度、合法令牌字符集）才按裸 BDUSS 处理
  const single = stripQuotes(withoutHeader);
  const withoutPadding = single.replace(/={1,2}$/, '');
  const looksLikeBareToken =
    single.length >= 16 &&
    !/[\s;=]/.test(withoutPadding) &&
    /^[A-Za-z0-9\-_~.+/%]+={0,2}$/.test(single);
  if (looksLikeBareToken) {
    return {
      bduss: single,
      stoken: '',
      hasBduss: true,
      hasStoken: false,
      usedBfess: false,
      format: 'bare',
    };
  }

  return emptyResult();
}

/** 检测输入是否包含结构化 Cookie（而非裸 BDUSS），用于输入框粘贴时自动拆分 */
export function looksLikeCookieBundle(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) return false;
  if (/^cookie\s*:/i.test(trimmed)) return true;
  if ((trimmed.startsWith('[') || trimmed.startsWith('{')) && /bduss|stoken/i.test(trimmed)) return true;
  return /(?:^|[;\s])(BDUSS|BDUSS_BFESS|STOKEN|STOKEN_BFESS)\s*=/i.test(trimmed);
}
