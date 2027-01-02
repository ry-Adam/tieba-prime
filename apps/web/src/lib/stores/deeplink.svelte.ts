/**
 * 贴吧通用深链智能路由与短链解析调度。
 * 支持本地直达、后端短链解析（离线优雅降级）、以及冷/热启动排队派发。
 */
import { api, type ResolvedLinkResponse } from '../api';
import {
  needsRemoteResolve,
  parseTiebaLink,
  type ParsedTiebaTarget,
} from '../utils/tieba-link';
import { data } from './data.svelte';
import { ui } from './ui.svelte';
import { workspace } from './workspace.svelte';

export interface OpenTiebaLinkOptions {
  allowRemoteResolve?: boolean;
  source?: string;
}

const positiveInt = (value: unknown): number | undefined => {
  const n = Number(value);
  return Number.isSafeInteger(n) && n > 0 ? n : undefined;
};

const nonEmptyStr = (value: unknown): string | undefined => {
  if (typeof value !== 'string') return undefined;
  const trimmed = value.trim();
  return trimmed || undefined;
};

function forumEntryByName(raw: string) {
  const fname = raw.trim().replace(/吧$/, '').trim();
  if (!fname) return undefined;
  return data.forums.value.find((f) => f.fname.replace(/吧$/, '').trim() === fname);
}

async function openForumTarget(target: Extract<ParsedTiebaTarget, { kind: 'forum' }>): Promise<boolean> {
  const goodOnly = target.tab === 'good' ? true : undefined;
  if (target.fid) {
    const known = data.forum(target.fid);
    workspace.openForum(target.fid, known?.fname ?? target.kw ?? '', 'feed', goodOnly ? { goodOnly } : undefined);
    return true;
  }
  const kw = target.kw?.trim().replace(/吧$/, '').trim();
  if (!kw) return false;
  const known = forumEntryByName(kw);
  if (known) {
    workspace.openForum(known.fid, known.fname, 'feed', goodOnly ? { goodOnly } : undefined);
    return true;
  }
  try {
    const res = await api.searchForums(kw);
    const exact =
      res.items.find((f) => f.fname.replace(/吧$/, '').trim() === kw) ??
      res.items.find((f) => f.fname.replace(/吧$/, '').trim().toLowerCase() === kw.toLowerCase());
    if (exact) {
      workspace.openForum(exact.fid, exact.fname, 'feed', goodOnly ? { goodOnly } : undefined);
      return true;
    }
  } catch {
    // 离线或搜索失败时直接以 fid=0 + fname 只读打开
  }
  workspace.openForum(0, kw, 'feed', goodOnly ? { goodOnly } : undefined);
  return true;
}

function targetFromResolved(res: ResolvedLinkResponse, rawInput: string): ParsedTiebaTarget | null {
  const resolvedUrl = nonEmptyStr(res.resolved_url) ?? nonEmptyStr(res.url);
  if (resolvedUrl) {
    const parsed = parseTiebaLink(resolvedUrl);
    if (parsed && parsed.kind !== 'shortlink') return parsed;
  }
  const kind = nonEmptyStr(res.kind)?.toLowerCase();
  if (kind === 'thread' || (!kind && positiveInt(res.tid))) {
    const tid = positiveInt(res.tid);
    if (!tid) return null;
    return {
      kind: 'thread',
      tid,
      fid: positiveInt(res.fid),
      pid: positiveInt(res.pid),
      cid: positiveInt(res.cid),
      seeLz: typeof res.see_lz === 'boolean' ? res.see_lz : undefined,
      rawUrl: resolvedUrl ?? rawInput,
    };
  }
  if (kind === 'forum' || (!kind && (positiveInt(res.fid) || nonEmptyStr(res.kw) || nonEmptyStr(res.fname)))) {
    const kw = nonEmptyStr(res.kw) ?? nonEmptyStr(res.fname);
    const fid = positiveInt(res.fid);
    if (!kw && !fid) return null;
    return {
      kind: 'forum',
      kw: kw?.replace(/吧$/, ''),
      fid,
      tab: res.tab?.toLowerCase() === 'good' ? 'good' : undefined,
      rawUrl: resolvedUrl ?? rawInput,
    };
  }
  if (
    kind === 'user' ||
    (!kind && (nonEmptyStr(res.portrait) || nonEmptyStr(res.user_name) || nonEmptyStr(res.username) || res.tieba_uid || res.uid))
  ) {
    const portrait = nonEmptyStr(res.portrait);
    const username = nonEmptyStr(res.user_name) ?? nonEmptyStr(res.username);
    const tiebaUid = res.tieba_uid !== undefined && res.tieba_uid !== null ? String(res.tieba_uid).trim() || undefined : undefined;
    const uid = res.uid !== undefined && res.uid !== null ? String(res.uid).trim() || undefined : undefined;
    if (!portrait && !username && !tiebaUid && !uid) return null;
    return {
      kind: 'user',
      portrait,
      username,
      tiebaUid,
      uid,
      rawUrl: resolvedUrl ?? rawInput,
    };
  }
  if (kind === 'hottopic' || kind === 'topic' || (!kind && (nonEmptyStr(res.topic_name) || positiveInt(res.topic_id)))) {
    return {
      kind: 'hottopic',
      topicName: nonEmptyStr(res.topic_name),
      topicId: positiveInt(res.topic_id),
      rawUrl: resolvedUrl ?? rawInput,
    };
  }
  if (kind === 'search' || (!kind && (nonEmptyStr(res.query) || nonEmptyStr(res.qw)))) {
    const query = nonEmptyStr(res.query) ?? nonEmptyStr(res.qw);
    if (!query) return null;
    return {
      kind: 'search',
      query,
      forumName: nonEmptyStr(res.forum_name)?.replace(/吧$/, ''),
      rawUrl: resolvedUrl ?? rawInput,
    };
  }
  return null;
}

async function routeTarget(target: ParsedTiebaTarget, rawInput: string, allowRemoteResolve: boolean): Promise<boolean> {
  switch (target.kind) {
    case 'thread': {
      ui.dismissForNavigation();
      workspace.openThread({
        tid: target.tid,
        fid: target.fid,
        pid: target.pid,
        cid: target.cid,
        seeLz: target.seeLz,
      });
      return true;
    }
    case 'forum': {
      ui.dismissForNavigation();
      return openForumTarget(target);
    }
    case 'user': {
      // 打开/替换档案抽屉本身，不收起抽屉
      const query = target.portrait || target.username || target.tiebaUid || target.uid;
      if (!query) return false;
      ui.openProfile(query);
      return true;
    }
    case 'hottopic': {
      ui.dismissForNavigation();
      if (target.topicName) {
        workspace.openHotTopic({ name: target.topicName, topicId: target.topicId });
        return true;
      }
      if (target.topicId) {
        workspace.openHotTopic({ name: `话题 ${target.topicId}`, topicId: target.topicId });
        return true;
      }
      workspace.openHome('hot');
      return true;
    }
    case 'search': {
      ui.dismissForNavigation();
      if (target.forumName) {
        const known = forumEntryByName(target.forumName);
        data.setSearchForumScope({ fid: known?.fid, fname: known?.fname ?? target.forumName });
      } else {
        data.setSearchForumScope(null);
      }
      data.searchQuery = target.query;
      workspace.openPage('search');
      return true;
    }
    case 'shortlink': {
      if (!allowRemoteResolve) return false;
      try {
        const resolved = await api.resolveLink(target.url || rawInput);
        const next = targetFromResolved(resolved, rawInput);
        if (next && next.kind !== 'shortlink') {
          return routeTarget(next, rawInput, false);
        }
      } catch {
        // 服务端离线或接口不可用时优雅降级
      }
      ui.toast('暂无法解析该贴吧短链，请检查网络或稍后重试', 'info');
      return false;
    }
  }
}

/**
 * 统一打开任意贴吧网页链接、App Scheme、短链或混合分享文案。
 * 返回 true 表示已被应用内路由接管，false 表示无法识别或解析失败。
 */
export async function openTiebaLink(
  rawInput: string,
  opts: OpenTiebaLinkOptions = {},
): Promise<boolean> {
  const allowRemoteResolve = opts.allowRemoteResolve !== false;
  const trimmed = typeof rawInput === 'string' ? rawInput.trim() : '';
  if (!trimmed) return false;

  const parsed = parseTiebaLink(trimmed);
  if (parsed) {
    return routeTarget(parsed, trimmed, allowRemoteResolve);
  }

  // 若本地规则判定需远程解析（例如将来扩展的短链域名）或显式允许远程回退
  if (allowRemoteResolve && needsRemoteResolve(trimmed)) {
    return routeTarget({ kind: 'shortlink', url: trimmed, rawUrl: trimmed }, trimmed, true);
  }

  return false;
}

/** 从当前 Web 页面 URL 查询参数或 Hash（?open=<encodedUrl> 或 #/p/<tid>）提取待打开深链 */
export function extractWebDeepLink(loc: Pick<Location, 'search' | 'hash'>): string | null {
  try {
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- temporary URLSearchParams inside pure parser
    const params = new URLSearchParams(loc.search || '');
    const openParam = params.get('open');
    if (openParam && openParam.trim()) {
      return openParam.trim();
    }
    const hash = (loc.hash || '').trim();
    const threadHash = hash.match(/^#\/p\/(\d+)(?:[/?#].*)?$/i);
    if (threadHash) {
      return `https://tieba.baidu.com/p/${threadHash[1]}${hash.includes('?') ? hash.slice(hash.indexOf('?')) : ''}`;
    }
  } catch {
    // 忽略异常 URL
  }
  return null;
}

/** 检测用户点击是否为普通左键单点（排除 Ctrl/Cmd/Shift/Alt 与中键新标签打开） */
export function isPrimaryUnmodifiedClick(event: MouseEvent): boolean {
  return (
    event.button === 0 &&
    !event.metaKey &&
    !event.ctrlKey &&
    !event.shiftKey &&
    !event.altKey
  );
}
