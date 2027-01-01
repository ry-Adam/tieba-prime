/**
 * 通用贴吧链接与分享文案解析器（纯函数、零运行时依赖）。
 *
 * 支持：
 * - 全部贴吧网页域名（tieba.baidu.com / c.tieba.baidu.com / wapp.baidu.com / tiebac.baidu.com / m.tieba.com / tieba.baidu.com.cn / jump2.bdimg.com / jump.bdimg.com）
 * - 官方与自定义 App Scheme（com.baidu.tieba:// 含 unidispatch 与嵌套 obj_param2/extra、tbopen://、tieba://、tiebaprime://）
 * - safecheck / checkurl 本地解包
 * - GBK/GB18030 旧链接智能百分号解码（如 kw=%C9%E3%D3%B0 -> 摄影）
 * - 短链/不透明跳转识别（dwz.cn / mr.baidu.com / mbd.baidu.com / tb.cn / c.tieba.baidu.com 不透明路径 -> needsRemoteResolve = true）
 * - 混合分享文案 / 口令中的链接提取
 * - 严格拒绝 javascript: / data: / file: 等危险协议与普通非链接文本
 */

export type ParsedTiebaTarget =
  | {
      kind: 'thread';
      tid: number;
      fid?: number;
      pid?: number;
      cid?: number;
      seeLz?: boolean;
      rawUrl: string;
    }
  | {
      kind: 'forum';
      kw?: string;
      fid?: number;
      tab?: 'good';
      rawUrl: string;
    }
  | {
      kind: 'user';
      portrait?: string;
      username?: string;
      tiebaUid?: string;
      uid?: string;
      rawUrl: string;
    }
  | {
      kind: 'hottopic';
      topicName?: string;
      topicId?: number;
      rawUrl: string;
    }
  | {
      kind: 'search';
      query: string;
      forumName?: string;
      rawUrl: string;
    }
  | {
      kind: 'shortlink';
      url: string;
      rawUrl: string;
    };

const MAX_UNWRAP_DEPTH = 4;

const FORBIDDEN_SCHEME_RE = /^(?:javascript|data|file|vbscript|blob|about|chrome|filesystem):/i;

const TIEBA_WEB_HOSTS = new Set([
  'tieba.baidu.com',
  'c.tieba.baidu.com',
  'wapp.baidu.com',
  'tiebac.baidu.com',
  'm.tieba.com',
  'tieba.baidu.com.cn',
  'tieba.com',
  'www.tieba.com',
  'jump2.bdimg.com',
  'jump.bdimg.com',
]);

const SAFECHECK_HOSTS = new Set(['jump2.bdimg.com', 'jump.bdimg.com']);

const SHORTLINK_HOSTS = new Set(['dwz.cn', 'mr.baidu.com', 'mbd.baidu.com', 'tb.cn']);

const APP_SCHEMES = ['com.baidu.tieba', 'tbopen', 'tieba', 'tiebaprime'] as const;

const KNOWN_BARE_HOSTS = [
  'tieba.baidu.com.cn',
  'c.tieba.baidu.com',
  'tieba.baidu.com',
  'tiebac.baidu.com',
  'wapp.baidu.com',
  'm.tieba.com',
  'jump2.bdimg.com',
  'jump.bdimg.com',
  'mr.baidu.com',
  'mbd.baidu.com',
  'dwz.cn',
  'tb.cn',
];

const utf8FatalDecoder = new TextDecoder('utf-8', { fatal: true });
const gb18030Decoder = new TextDecoder('gb18030');

function isHexByte(str: string, index: number): boolean {
  if (index + 2 >= str.length || str[index] !== '%') return false;
  const a = str.charCodeAt(index + 1);
  const b = str.charCodeAt(index + 2);
  const isHex = (c: number) =>
    (c >= 48 && c <= 57) || (c >= 65 && c <= 70) || (c >= 97 && c <= 102);
  return isHex(a) && isHex(b);
}

/**
 * 智能百分号解码：先按 UTF-8（fatal: true）严格解码，失败时自动回退至 GB18030，
 * 让历史 GBK 贴吧链接（如 kw=%C9%E3%D3%B0）能正确还原为「摄影」。
 */
export function decodePercentSmart(raw: string): string {
  if (!raw || !raw.includes('%')) return raw;
  const parts: string[] = [];
  let i = 0;
  while (i < raw.length) {
    if (isHexByte(raw, i)) {
      const bytes: number[] = [];
      const start = i;
      while (i < raw.length && isHexByte(raw, i)) {
        bytes.push(parseInt(raw.slice(i + 1, i + 3), 16));
        i += 3;
      }
      const arr = new Uint8Array(bytes);
      try {
        parts.push(utf8FatalDecoder.decode(arr));
      } catch {
        try {
          parts.push(gb18030Decoder.decode(arr));
        } catch {
          parts.push(raw.slice(start, i));
        }
      }
    } else {
      const start = i;
      while (i < raw.length && !isHexByte(raw, i)) i += 1;
      parts.push(raw.slice(start, i));
    }
  }
  return parts.join('');
}

function decodeQueryValue(raw: string): string {
  return decodePercentSmart(raw.replace(/\+/g, ' '));
}

function stripControls(input: string): string {
  let out = '';
  for (let i = 0; i < input.length; i += 1) {
    const code = input.charCodeAt(i);
    if (code <= 0x1f || code === 0x7f) continue;
    out += input[i];
  }
  return out;
}

function hasForbiddenScheme(input: string): boolean {
  const cleaned = stripControls(input).trimStart();
  return FORBIDDEN_SCHEME_RE.test(cleaned);
}

function parseRawQueryParams(search: string): Map<string, string> {
  const params = new Map<string, string>();
  const trimmed = search.startsWith('?') ? search.slice(1) : search;
  if (!trimmed) return params;
  for (const part of trimmed.split('&')) {
    if (!part) continue;
    const eq = part.indexOf('=');
    const rawKey = eq >= 0 ? part.slice(0, eq) : part;
    const rawVal = eq >= 0 ? part.slice(eq + 1) : '';
    const key = decodeQueryValue(rawKey).trim().toLowerCase();
    if (!key) continue;
    // 保留首个非空值，避免空占位参数覆盖有效值
    if (!params.has(key) || params.get(key) === '') {
      params.set(key, decodeQueryValue(rawVal));
    }
  }
  return params;
}

function getParam(params: Map<string, string>, ...keys: string[]): string | undefined {
  for (const key of keys) {
    const value = params.get(key.toLowerCase());
    if (typeof value === 'string') {
      const trimmed = value.trim();
      if (trimmed) return trimmed;
    }
  }
  return undefined;
}

function positiveInt(raw: string | number | undefined | null): number | undefined {
  if (raw === undefined || raw === null) return undefined;
  if (typeof raw === 'number') {
    return Number.isSafeInteger(raw) && raw > 0 ? raw : undefined;
  }
  const s = String(raw).trim();
  if (!/^\d+$/.test(s)) return undefined;
  const n = Number(s);
  return Number.isSafeInteger(n) && n > 0 ? n : undefined;
}

function parseSeeLz(raw: string | undefined): boolean | undefined {
  if (!raw) return undefined;
  const v = raw.trim().toLowerCase();
  if (v === '1' || v === 'true' || v === 'yes') return true;
  if (v === '0' || v === 'false' || v === 'no') return false;
  return undefined;
}

function normalizeForumName(raw: string | undefined): string | undefined {
  if (!raw) return undefined;
  const cleaned = raw.trim().replace(/吧$/, '').trim();
  return cleaned || undefined;
}

function splitUrlParts(raw: string): { scheme: string; rest: string; host: string; path: string; search: string; hash: string } | null {
  const m = raw.match(/^([a-z][a-z0-9+.-]*):(\/\/)?(.*)$/i);
  if (!m) return null;
  const scheme = m[1].toLowerCase();
  const afterScheme = m[3];
  const hashIdx = afterScheme.indexOf('#');
  const beforeHash = hashIdx >= 0 ? afterScheme.slice(0, hashIdx) : afterScheme;
  const hash = hashIdx >= 0 ? afterScheme.slice(hashIdx + 1) : '';
  const queryIdx = beforeHash.indexOf('?');
  const pathPart = queryIdx >= 0 ? beforeHash.slice(0, queryIdx) : beforeHash;
  const search = queryIdx >= 0 ? beforeHash.slice(queryIdx + 1) : '';

  let host = '';
  let path = pathPart;
  if (m[2] === '//') {
    const slashIdx = pathPart.indexOf('/');
    const authority = slashIdx >= 0 ? pathPart.slice(0, slashIdx) : pathPart;
    path = slashIdx >= 0 ? pathPart.slice(slashIdx) : '/';
    // 去掉可能存在的 userinfo 与端口
    const atIdx = authority.lastIndexOf('@');
    const hostPort = atIdx >= 0 ? authority.slice(atIdx + 1) : authority;
    host = hostPort.replace(/:\d+$/, '').toLowerCase();
  } else {
    if (!path.startsWith('/')) path = `/${path}`;
  }

  return { scheme, rest: afterScheme, host, path, search, hash };
}

function isTiebaWebHost(host: string): boolean {
  const h = host.toLowerCase();
  if (TIEBA_WEB_HOSTS.has(h)) return true;
  return h.endsWith('.tieba.baidu.com');
}

function isShortlinkHost(host: string): boolean {
  const h = host.toLowerCase();
  if (SHORTLINK_HOSTS.has(h)) return true;
  return h.endsWith('.dwz.cn');
}

function isAppScheme(scheme: string): boolean {
  return (APP_SCHEMES as readonly string[]).includes(scheme.toLowerCase());
}

function trimTrailingPunctuation(raw: string): string {
  let out = raw;
  while (out.length > 0) {
    const last = out[out.length - 1];
    if ('.,;:!?)}]>，。！？；：、）】》」』”’"\'`'.includes(last)) {
      if (last === ')') {
        const opens = (out.match(/\(/g) ?? []).length;
        const closes = (out.match(/\)/g) ?? []).length;
        if (closes <= opens) break;
      }
      out = out.slice(0, -1);
      continue;
    }
    break;
  }
  return out;
}

function extractCandidatesFromText(rawInput: string): string[] {
  const candidates: string[] = [];
  const seen = new Set<string>();
  const add = (value: string) => {
    const trimmed = trimTrailingPunctuation(value.trim());
    if (!trimmed || seen.has(trimmed)) return;
    if (hasForbiddenScheme(trimmed)) return;
    seen.add(trimmed);
    candidates.push(trimmed);
  };

  // 1. 先提取明确带协议的链接（http/https 与贴吧相关 App Scheme）
  const schemeRe = /(?:https?|com\.baidu\.tieba|tbopen|tieba|tiebaprime):\/\/[^\s<>"'「」『』【】《》，。！？；：、（）()]+/gi;
  for (const match of rawInput.matchAll(schemeRe)) {
    add(match[0]);
  }

  // 2. 提取无协议的已知贴吧/短链域名（如 share 文案中的 tieba.baidu.com/p/123456）
  const hostPattern = KNOWN_BARE_HOSTS.map((h) => h.replace(/\./g, '\\.')).join('|');
  const bareRe = new RegExp(
    `(?:^|[\\s:：，。、【】「」『』(\\[（])((?:${hostPattern})(?:\\/[^\\s<>"'「」『』【】《》，。！？；：、（）()]*)?)`,
    'gi',
  );
  for (const match of rawInput.matchAll(bareRe)) {
    const raw = match[1];
    if (!raw) continue;
    add(`https://${raw}`);
  }

  return candidates;
}

function mergeNestedParams(base: Map<string, string>, depth = 0): Map<string, string> {
  if (depth >= 3) return base;
  const merged = new Map(base);
  const nestedKeys = ['obj_param2', 'extra', 'params', 'ext_params', 'param'];

  for (const key of nestedKeys) {
    const rawVal = base.get(key);
    if (!rawVal) continue;
    let candidate = rawVal.trim();
    if (!candidate) continue;

    // 可能被多层 percent-encode
    for (let i = 0; i < 2; i += 1) {
      if (candidate.startsWith('%7b') || candidate.startsWith('%7B') || candidate.includes('%3D') || candidate.includes('%26')) {
        const decoded = decodePercentSmart(candidate);
        if (decoded === candidate) break;
        candidate = decoded.trim();
      } else {
        break;
      }
    }

    if (candidate.startsWith('{') && candidate.endsWith('}')) {
      try {
        const parsed = JSON.parse(candidate) as Record<string, unknown>;
        if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
          for (const [k, v] of Object.entries(parsed)) {
            const lk = k.trim().toLowerCase();
            if (!lk || v === null || v === undefined) continue;
            if (typeof v === 'object') {
              if (!merged.has(lk)) merged.set(lk, JSON.stringify(v));
            } else {
              const sv = String(v).trim();
              if (sv && (!merged.has(lk) || merged.get(lk) === '')) {
                merged.set(lk, sv);
              }
            }
          }
          // 递归展开嵌套 JSON 中的 obj_param2 / extra
          const nested = mergeNestedParams(merged, depth + 1);
          for (const [nk, nv] of nested) {
            if (!merged.has(nk) || merged.get(nk) === '') merged.set(nk, nv);
          }
        }
      } catch {
        // 非法 JSON 静默忽略
      }
    } else if (candidate.includes('=')) {
      const sub = parseRawQueryParams(candidate);
      for (const [k, v] of sub) {
        if (v && (!merged.has(k) || merged.get(k) === '')) merged.set(k, v);
      }
      const nested = mergeNestedParams(sub, depth + 1);
      for (const [nk, nv] of nested) {
        if (!merged.has(nk) || merged.get(nk) === '') merged.set(nk, nv);
      }
    }
  }
  return merged;
}

function parseHashPidCid(hash: string): { pid?: number; cid?: number } {
  const clean = hash.trim().replace(/^#/, '');
  if (!clean) return {};
  const pair = clean.match(/^(\d+)_(\d+)$/);
  if (pair) {
    return { pid: positiveInt(pair[1]), cid: positiveInt(pair[2]) };
  }
  const pidMatch = clean.match(/^(?:post_?|floor_?|l)?(\d+)$/i);
  if (pidMatch) return { pid: positiveInt(pidMatch[1]) };
  if (clean.includes('=')) {
    const hashParams = parseRawQueryParams(clean);
    return {
      pid: positiveInt(getParam(hashParams, 'pid', 'post_id')),
      cid: positiveInt(getParam(hashParams, 'cid', 'comment_id')),
    };
  }
  return {};
}

function buildThreadTarget(
  tid: number,
  params: Map<string, string>,
  hash: string,
  rawUrl: string,
): ParsedTiebaTarget {
  const hashIds = parseHashPidCid(hash);
  const pid = positiveInt(getParam(params, 'pid', 'post_id')) ?? hashIds.pid;
  const cid = positiveInt(getParam(params, 'cid', 'comment_id', 'reply_id')) ?? hashIds.cid;
  const fid = positiveInt(getParam(params, 'fid', 'forum_id'));
  const seeLz = parseSeeLz(getParam(params, 'see_lz', 'lz_only', 'seelz', 'is_lz'));

  const target: Extract<ParsedTiebaTarget, { kind: 'thread' }> = {
    kind: 'thread',
    tid,
    rawUrl,
  };
  if (fid) target.fid = fid;
  if (pid) target.pid = pid;
  if (cid) target.cid = cid;
  if (seeLz !== undefined) target.seeLz = seeLz;
  return target;
}

function buildForumTarget(params: Map<string, string>, rawUrl: string, forceGood = false): ParsedTiebaTarget | null {
  const kw = normalizeForumName(getParam(params, 'kw', 'word', 'fname', 'forum_name', 'tieba_name'));
  const fid = positiveInt(getParam(params, 'fid', 'forum_id'));
  if (!kw && !fid) return null;
  const rawTab = getParam(params, 'tab', 'sub_tab', 'type')?.toLowerCase();
  const isGood =
    forceGood ||
    rawTab === 'good' ||
    rawTab === 'essence' ||
    getParam(params, 'good', 'is_good', 'good_only') === '1' ||
    getParam(params, 'good', 'is_good', 'good_only')?.toLowerCase() === 'true';

  const target: Extract<ParsedTiebaTarget, { kind: 'forum' }> = {
    kind: 'forum',
    rawUrl,
  };
  if (kw) target.kw = kw;
  if (fid) target.fid = fid;
  if (isGood) target.tab = 'good';
  return target;
}

function buildUserTarget(params: Map<string, string>, rawUrl: string, pathPortrait?: string): ParsedTiebaTarget | null {
  const portrait =
    getParam(params, 'portrait', 'id', 'user_portrait')?.trim() || pathPortrait?.trim() || undefined;
  const username = getParam(params, 'un', 'user_name', 'username', 'name');
  const tiebaUid = getParam(params, 'tieba_uid', 'tb_uid');
  const uid = getParam(params, 'uid', 'user_id', 'uk');

  if (!portrait && !username && !tiebaUid && !uid) return null;
  const target: Extract<ParsedTiebaTarget, { kind: 'user' }> = {
    kind: 'user',
    rawUrl,
  };
  if (portrait) target.portrait = portrait;
  if (username) target.username = username;
  if (tiebaUid) target.tiebaUid = tiebaUid;
  if (uid) target.uid = uid;
  return target;
}

function buildHotTopicTarget(params: Map<string, string>, rawUrl: string, pathId?: number, pathName?: string): ParsedTiebaTarget {
  const topicId = positiveInt(getParam(params, 'topic_id', 'topicid', 'id')) ?? pathId;
  const topicName =
    getParam(params, 'topic_name', 'topicname', 'name', 'title', 'kw', 'word') ?? pathName;
  const target: Extract<ParsedTiebaTarget, { kind: 'hottopic' }> = {
    kind: 'hottopic',
    rawUrl,
  };
  if (topicName) target.topicName = topicName;
  if (topicId) target.topicId = topicId;
  return target;
}

function buildSearchTarget(params: Map<string, string>, rawUrl: string): ParsedTiebaTarget | null {
  const query = getParam(params, 'qw', 'q', 'query', 'keyword', 'word');
  if (!query) return null;
  const forumName = normalizeForumName(getParam(params, 'kw', 'fname', 'forum_name'));
  const target: Extract<ParsedTiebaTarget, { kind: 'search' }> = {
    kind: 'search',
    query,
    rawUrl,
  };
  if (forumName) target.forumName = forumName;
  return target;
}

function tryUnwrapRedirectUrl(
  params: Map<string, string>,
  rawUrl: string,
  depth: number,
  keys: readonly string[],
): ParsedTiebaTarget | null | undefined {
  for (const key of keys) {
    const rawTarget = params.get(key);
    if (!rawTarget) continue;
    let candidate = rawTarget.trim();
    if (!candidate) continue;
    // 兼容多层 encodeURIComponent 的跳转地址
    for (let i = 0; i < 2; i += 1) {
      if (/%[0-9a-f]{2}/i.test(candidate) && !/^https?:\/\//i.test(candidate) && !isKnownSchemePrefix(candidate)) {
        const next = decodePercentSmart(candidate);
        if (next === candidate) break;
        candidate = next.trim();
      } else {
        break;
      }
    }
    if (hasForbiddenScheme(candidate)) return null;
    if (/^https?:\/\//i.test(candidate) || isKnownSchemePrefix(candidate)) {
      const inner = parseCandidateUrl(candidate, depth + 1, rawUrl);
      if (inner) return inner;
      return null;
    }
  }
  return undefined;
}

function isKnownSchemePrefix(raw: string): boolean {
  const lower = raw.trim().toLowerCase();
  return APP_SCHEMES.some((s) => lower.startsWith(`${s}://`));
}

function parseAppScheme(
  parts: NonNullable<ReturnType<typeof splitUrlParts>>,
  rawUrl: string,
  depth: number,
): ParsedTiebaTarget | null {
  const rawParams = parseRawQueryParams(parts.search);
  const params = mergeNestedParams(rawParams);
  const host = parts.host.toLowerCase();
  const path = parts.path || '/';
  const lowerPath = path.toLowerCase();
  const route = `${host}${lowerPath}`;

  // tbopen:// / tieba:// / tiebaprime:// 里常见 url / h5Url / target 包装
  const unwrapped = tryUnwrapRedirectUrl(params, rawUrl, depth, ['url', 'h5url', 'h5_url', 'target', 'scheme', 'link', 'jump_url', 'redirect']);
  if (unwrapped !== undefined) return unwrapped;

  // tiebaprime://open?kind=...
  if (parts.scheme === 'tiebaprime' && (host === 'open' || lowerPath === '/open')) {
    const kind = getParam(params, 'kind')?.toLowerCase();
    if (kind === 'thread') {
      const tid = positiveInt(getParam(params, 'tid', 'kz', 'thread_id'));
      if (tid) return buildThreadTarget(tid, params, parts.hash, rawUrl);
    } else if (kind === 'forum') {
      return buildForumTarget(params, rawUrl);
    } else if (kind === 'user') {
      return buildUserTarget(params, rawUrl);
    } else if (kind === 'hottopic' || kind === 'topic') {
      return buildHotTopicTarget(params, rawUrl);
    } else if (kind === 'search') {
      return buildSearchTarget(params, rawUrl);
    }
  }

  // 两个斜杠时资源类型在 host，三个斜杠时资源类型在 path。
  if (parts.scheme === 'tiebaprime') {
    const resourcePath = host ? `/${host}${path}` : path;
    const shorthand = resourcePath.match(/^\/(forum|thread|user)\/([^/]+)\/?$/i);
    if (shorthand) {
      const identifier = decodePercentSmart(shorthand[2]);
      switch (shorthand[1].toLowerCase()) {
        case 'forum':
          params.set('kw', identifier);
          return buildForumTarget(params, rawUrl);
        case 'thread': {
          const tid = positiveInt(identifier);
          return tid ? buildThreadTarget(tid, params, parts.hash, rawUrl) : null;
        }
        case 'user':
          params.set('un', identifier);
          return buildUserTarget(params, rawUrl);
      }
    }
  }

  // tbopen://m.tieba.baidu.com/p/123456 等带完整贴吧域名的形态
  if (host && (isTiebaWebHost(host) || host === 'm.tieba.baidu.com')) {
    return parseWebPath(host, path, params, parts.hash, rawUrl, depth);
  }

  // 路径携带 /p/<tid> 或 host 为 p / thread（如 tieba://p/1234）
  const pMatch = path.match(/^\/p\/(\d+)/);
  if (pMatch) {
    const tid = positiveInt(pMatch[1]);
    if (tid) return buildThreadTarget(tid, params, parts.hash, rawUrl);
  }
  const threadPathMatch = path.match(/^\/thread\/(\d+)/i);
  if (threadPathMatch) {
    const tid = positiveInt(threadPathMatch[1]);
    if (tid) return buildThreadTarget(tid, params, parts.hash, rawUrl);
  }
  if (host === 'p' || host === 'thread') {
    const hostTid = path.match(/^\/(\d+)/);
    const tid = positiveInt(hostTid?.[1]);
    if (tid) return buildThreadTarget(tid, params, parts.hash, rawUrl);
  }

  // unidispatch/* 及简写路由
  if (
    route.startsWith('unidispatch/pb') ||
    route.includes('/pb') ||
    host === 'pb' ||
    host === 'thread' ||
    host === 'jumptopage'
  ) {
    const tid = positiveInt(getParam(params, 'tid', 'kz', 'thread_id', 'obj_id'));
    if (tid) return buildThreadTarget(tid, params, parts.hash, rawUrl);
  }

  if (
    route.startsWith('unidispatch/frs') ||
    route.includes('/frs') ||
    host === 'frs' ||
    host === 'forum' ||
    host === 'frspage'
  ) {
    const forum = buildForumTarget(params, rawUrl);
    if (forum) return forum;
  }

  if (
    route.startsWith('unidispatch/usercenter') ||
    route.includes('/usercenter') ||
    route.includes('/user') ||
    host === 'usercenter' ||
    host === 'user' ||
    host === 'profile'
  ) {
    return buildUserTarget(params, rawUrl);
  }

  if (
    route.startsWith('unidispatch/search') ||
    route.includes('/search') ||
    host === 'search'
  ) {
    return buildSearchTarget(params, rawUrl);
  }

  if (
    route.startsWith('unidispatch/topic') ||
    route.includes('/hottopic') ||
    route.includes('/topic') ||
    host === 'hottopic' ||
    host === 'topic'
  ) {
    return buildHotTopicTarget(params, rawUrl);
  }

  // 兜底：若 nested obj_param2/extra 已解析出明确的目标参数
  const fallbackTid = positiveInt(getParam(params, 'tid', 'kz', 'thread_id'));
  if (fallbackTid) return buildThreadTarget(fallbackTid, params, parts.hash, rawUrl);

  const fallbackSearch = buildSearchTarget(params, rawUrl);
  if (fallbackSearch) return fallbackSearch;

  const fallbackForum = buildForumTarget(params, rawUrl);
  if (fallbackForum) return fallbackForum;

  const fallbackUser = buildUserTarget(params, rawUrl);
  if (fallbackUser) return fallbackUser;

  // 若是 tbopen:// 的贴吧链接但含有远程 URL 参数未识别出，不做猜测
  return null;
}

function parseWebPath(
  host: string,
  path: string,
  params: Map<string, string>,
  hash: string,
  rawUrl: string,
  depth: number,
): ParsedTiebaTarget | null {
  const lowerPath = path.toLowerCase();

  // safecheck / checkurl 本地解包
  if (
    SAFECHECK_HOSTS.has(host) ||
    lowerPath.startsWith('/safecheck') ||
    lowerPath.startsWith('/mo/q/checkurl')
  ) {
    const unwrapped = tryUnwrapRedirectUrl(params, rawUrl, depth, ['url', 'target', 'redirect', 'to']);
    if (unwrapped !== undefined) return unwrapped;
    return null;
  }

  // 帖子：/p/<tid>
  const pMatch = path.match(/^\/p\/(\d+)/);
  if (pMatch) {
    const tid = positiveInt(pMatch[1]);
    if (tid) return buildThreadTarget(tid, params, hash, rawUrl);
  }

  // 搜索：/f/search/res?qw=... 或 /f/search/fm?qw=...
  if (lowerPath.startsWith('/f/search')) {
    return buildSearchTarget(params, rawUrl);
  }

  // 精华区：/f/good?kw=...
  if (/^\/f\/good\/?$/i.test(path)) {
    return buildForumTarget(params, rawUrl, true);
  }

  // 贴吧或帖子：/f?kw=... / /f?kz=... / /f?fid=...
  if (/^\/f\/?$/i.test(path)) {
    const kz = positiveInt(getParam(params, 'kz', 'tid'));
    if (kz) return buildThreadTarget(kz, params, hash, rawUrl);
    return buildForumTarget(params, rawUrl);
  }

  // 手机版经典路径：/mo/q/m?kz=... / /mo/q/m?kw=...
  if (/^\/mo\/q\/m\/?$/i.test(path) || /^\/mo\/q\/word/i.test(path)) {
    const kz = positiveInt(getParam(params, 'kz', 'tid'));
    if (kz) return buildThreadTarget(kz, params, hash, rawUrl);
    const forum = buildForumTarget(params, rawUrl);
    if (forum) return forum;
    const user = buildUserTarget(params, rawUrl);
    if (user) return user;
  }

  // 用户主页：/home/main?id=...&un=... 或 /i/<id>
  if (lowerPath.startsWith('/home/main') || lowerPath.startsWith('/home/post') || lowerPath.startsWith('/home/')) {
    return buildUserTarget(params, rawUrl);
  }
  const iMatch = path.match(/^\/i\/([^/?#]+)/);
  if (iMatch) {
    const rawId = decodePercentSmart(iMatch[1]);
    if (rawId && rawId !== 'i') {
      return buildUserTarget(params, rawUrl, rawId);
    }
    return buildUserTarget(params, rawUrl);
  }

  // 热点话题：/hottopic/...
  if (lowerPath.startsWith('/hottopic')) {
    const idMatch = path.match(/^\/hottopic\/(?:detail|topic)\/(\d+)/i);
    const nameMatch = path.match(/^\/hottopic\/(?:detail|topic)\/([^/?#]+)/i);
    const pathId = idMatch ? positiveInt(idMatch[1]) : undefined;
    const pathName = !pathId && nameMatch ? decodePercentSmart(nameMatch[1]) : undefined;
    return buildHotTopicTarget(params, rawUrl, pathId, pathName);
  }

  // 某些带参数的移动端分享页（如 c.tieba.baidu.com/c/f/pb/page?kz=...）
  const kzFallback = positiveInt(getParam(params, 'kz', 'tid'));
  if (kzFallback) return buildThreadTarget(kzFallback, params, hash, rawUrl);

  // c.tieba.baidu.com 不透明短链/分享重定向 -> 交给服务端 resolve
  if (host === 'c.tieba.baidu.com' && path.length > 1) {
    return { kind: 'shortlink', url: rawUrl, rawUrl };
  }

  // 兜底：若路径是根路径但带 kw/fid
  const forumFallback = buildForumTarget(params, rawUrl);
  if (forumFallback) return forumFallback;

  const userFallback = buildUserTarget(params, rawUrl);
  if (userFallback) return userFallback;

  return null;
}

function parseCandidateUrl(candidate: string, depth: number, originalRawUrl?: string): ParsedTiebaTarget | null {
  if (depth > MAX_UNWRAP_DEPTH) return null;
  const cleaned = stripControls(candidate).trim();
  if (!cleaned || hasForbiddenScheme(cleaned)) return null;

  const parts = splitUrlParts(cleaned);
  if (!parts) return null;

  const rawUrl = originalRawUrl ?? cleaned;

  if (isAppScheme(parts.scheme)) {
    return parseAppScheme(parts, rawUrl, depth);
  }

  if (parts.scheme !== 'http' && parts.scheme !== 'https') {
    return null;
  }

  const host = parts.host.toLowerCase();
  if (isShortlinkHost(host)) {
    return { kind: 'shortlink', url: cleaned, rawUrl };
  }

  if (!isTiebaWebHost(host)) {
    return null;
  }

  const params = parseRawQueryParams(parts.search);
  return parseWebPath(host, parts.path, params, parts.hash, rawUrl, depth);
}

/**
 * 解析任意贴吧链接、App Scheme、短链或包含链接的混合分享文案。
 * 对危险协议（javascript:/data:/file:）与普通文本严格返回 null。
 */
export function parseTiebaLink(rawInput: string): ParsedTiebaTarget | null {
  if (typeof rawInput !== 'string') return null;
  const trimmed = rawInput.trim();
  if (!trimmed) return null;
  if (hasForbiddenScheme(trimmed)) return null;

  // 若整体就是一个带协议的 URL / Scheme，优先直接解析
  if (/^[a-z][a-z0-9+.-]*:\/\//i.test(trimmed) && !/\s/.test(trimmed)) {
    return parseCandidateUrl(trimmed, 0, trimmed);
  }

  // 从混合文案/口令中提取候选链接并逐个解析
  const candidates = extractCandidatesFromText(trimmed);
  for (const candidate of candidates) {
    const parsed = parseCandidateUrl(candidate, 0, candidate);
    if (parsed) return parsed;
  }
  return null;
}

/** 判断 URL 是否属于可应用内拦截或解析的贴吧链接 / App Scheme / 短链 */
export function isTiebaLink(rawUrl: string): boolean {
  if (typeof rawUrl !== 'string') return false;
  const trimmed = rawUrl.trim();
  if (!trimmed || hasForbiddenScheme(trimmed)) return false;
  const parsed = parseTiebaLink(trimmed);
  return parsed !== null;
}

/** 判断 URL 是否需要交给服务端进行短链 / 重定向解析 */
export function needsRemoteResolve(rawUrl: string): boolean {
  if (typeof rawUrl !== 'string') return false;
  const trimmed = rawUrl.trim();
  if (!trimmed || hasForbiddenScheme(trimmed)) return false;
  const parsed = parseTiebaLink(trimmed);
  return parsed?.kind === 'shortlink';
}

/** 为搜索智能识别条与剪贴板提示胶囊生成简短中文文案 */
export function describeParsedTiebaTarget(target: ParsedTiebaTarget): {
  label: string;
  action: string;
  summary: string;
} {
  switch (target.kind) {
    case 'thread': {
      const suffix = target.cid ? ' · 定位楼中楼' : target.pid ? ' · 定位楼层' : target.seeLz ? ' · 只看楼主' : '';
      return {
        label: `识别到贴子 #${target.tid}${suffix}`,
        action: '直接打开',
        summary: `贴子 #${target.tid}`,
      };
    }
    case 'forum': {
      const name = target.kw ? `${target.kw}吧` : `贴吧 #${target.fid}`;
      const suffix = target.tab === 'good' ? '（精品）' : '';
      return {
        label: `识别到 ${name}${suffix}`,
        action: '直接进入',
        summary: `${name}${suffix}`,
      };
    }
    case 'user': {
      const who = target.username || target.portrait || target.tiebaUid || target.uid || '';
      const detail = who && who.length <= 16 ? `「${who}」` : '';
      return {
        label: `识别到用户主页${detail}`,
        action: '直接查看',
        summary: `用户主页${detail}`,
      };
    }
    case 'hottopic': {
      const name = target.topicName ? `#${target.topicName}#` : target.topicId ? `话题 #${target.topicId}` : '热议话题';
      return {
        label: `识别到${name}`,
        action: '直接查看',
        summary: name,
      };
    }
    case 'search': {
      const where = target.forumName ? `（${target.forumName}吧）` : '';
      return {
        label: `识别到贴吧搜索「${target.query}」${where}`,
        action: '直接搜索',
        summary: `搜索「${target.query}」`,
      };
    }
    case 'shortlink': {
      return {
        label: '识别到贴吧短链 / 分享链接',
        action: '解析并打开',
        summary: '贴吧分享链接',
      };
    }
  }
}
