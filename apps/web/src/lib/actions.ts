/** 跨页面的动作：跳转、送去试跑、处置。组件只管调用，不各自拼参数。 */
import { api, errorText } from './api';
import { data, emptySample, type RuleSample } from './stores/data.svelte';
import { openTiebaLink } from './stores/deeplink.svelte';
import { ui } from './stores/ui.svelte';
import { workspace, type ForumSection, type PageKey } from './stores/workspace.svelte';
import type { DesktopLink } from './desktop-bridge';
import { mobile } from './mobile-bridge';
import type { JsonValue } from './types';
import { resolveForumOpenTarget } from './utils/forum-tab';
import { parseTiebaLink, safeHttpUrl, webUrl } from './utils/links';
import { isTiebaLink } from './utils/tieba-link';

export function openForumByName(raw: string): void {
  void resolveForumOpenTarget(raw, data.forums.value, (q) => api.searchForums(q)).then((target) => {
    if (!target) return;
    workspace.openForum(target.fid, target.fname);
  });
}

export function openLink(link: DesktopLink): void {
  if (link.kind === 'thread' && link.tid) workspace.openThread({ tid: link.tid, fid: link.fid, pid: link.pid });
  else if (link.kind === 'user') ui.openProfile(link.portrait ?? link.userName ?? link.url);
  else if (link.kind === 'forum' && link.fname) openForumByName(link.fname);
  else openWebUrl(link.url);
}

/** 正文里的链接：贴吧内部的直接用原生页面打开 */
export const openHref = (href: string): void => {
  if (isTiebaLink(href)) {
    void openTiebaLink(href, { source: 'in-app' });
    return;
  }
  openLink(parseTiebaLink(href));
};

export function openWebUrl(url: string, accountKey?: string, title?: string): void {
  const safe = safeHttpUrl(url);
  if (safe) workspace.openWeb(safe, accountKey ?? data.defaultAccount?.id, title);
  else ui.toast('这个链接打不开', 'danger');
}

export function sendToRuleTest(sample: Partial<RuleSample>): void {
  data.sample = { ...emptySample(), ...sample };
  data.sampleSeq += 1;
  ui.rulesAdvancedFocus = { section: 'test' };
  workspace.openPage('rules_advanced');
}

type JsonObject = { [key: string]: JsonValue | undefined };
const isObject = (v: unknown): v is JsonObject => typeof v === 'object' && v !== null && !Array.isArray(v);

/**
 * 助手卡片与系统通知共用的深链。
 * kind 与 DeepLinkCard.kind 一致；通知可以把字段平铺，也可以放在 target 里。
 */
export function openDeepLink(kind: string, target: unknown): void {
  const t = isObject(target) ? target : {};
  const scalar = isObject(target) || Array.isArray(target) ? undefined : target;
  const str = (...keys: string[]): string | undefined => {
    for (const key of keys) {
      const value = t[key];
      if ((typeof value === 'string' && value) || typeof value === 'number') return String(value);
    }
    return typeof scalar === 'string' || typeof scalar === 'number' ? String(scalar) : undefined;
  };
  const num = (key: string): number | undefined => {
    const n = Number(t[key]);
    return Number.isSafeInteger(n) && n > 0 ? n : undefined;
  };

  switch (kind) {
    case 'user': {
      // 打开/替换档案抽屉本身，不收起抽屉；全屏助手盖着它时要让位
      const query = str('portrait', 'tieba_uid', 'query', 'user_name');
      if (query) return ui.openProfile(query);
      break;
    }
    case 'thread': {
      const tid = num('tid') ?? Number(scalar);
      if (Number.isSafeInteger(tid) && tid > 0) {
        ui.dismissForNavigation();
        return workspace.openThread({
          tid,
          fid: num('fid'),
          pid: num('pid'),
          cid: num('cid'),
          floor: num('floor'),
          title: str('title'),
          accountId: str('account_id', 'accountId'),
        });
      }
      break;
    }
    case 'forum': {
      const fid = num('fid');
      const section = str('section') as ForumSection | undefined;
      const known = fid !== undefined ? data.forum(fid) : undefined;
      if (known) {
        ui.dismissForNavigation();
        return workspace.openForum(known.fid, known.fname, section);
      }
      if (fid !== undefined && fid > 0) {
        ui.dismissForNavigation();
        return workspace.openForum(fid, str('fname') ?? '', section);
      }
      const fname = str('fname');
      if (fname) {
        ui.dismissForNavigation();
        return openForumByName(fname);
      }
      break;
    }
    case 'web': {
      const url = str('url');
      if (url) {
        ui.dismissForNavigation();
        return openWebUrl(url);
      }
      break;
    }
    case 'loop_ban':
      ui.dismissForNavigation();
      workspace.batchSection = 'loop';
      return workspace.openPage('batch');
    case 'batch_job':
      ui.dismissForNavigation();
      workspace.batchSection = 'batch';
      return workspace.openPage('batch');
    case 'review':
      ui.dismissForNavigation();
      return workspace.openPage('inbox');
    case 'account':
      ui.dismissForNavigation();
      return workspace.openSettings('accounts');
    case 'rule':
      ui.dismissForNavigation();
      return workspace.openPage('rules');
    case 'inbox':
    case 'rules':
    case 'batch':
    case 'settings':
      ui.dismissForNavigation();
      return workspace.openPage(kind as PageKey);
  }
  ui.toast('这条内容已经找不到了', 'danger');
}

export function openNotification(link: unknown): void {
  if (!isObject(link)) return;
  // 助手在桌面端请求打开网页
  if (link.browser_action === 'open_browser_url') return openDeepLink('web', link.args);
  if (link.batch_job_id) return openDeepLink('batch_job', link);
  const kind =
    typeof link.kind === 'string' ? link.kind : link.tid ? 'thread' : link.portrait ? 'user' : link.fid ? 'forum' : '';
  if (kind === 'loop_ban') void data.loops.load();
  if (kind) openDeepLink(kind, link.target ?? link);
}

/** 解析安卓通知 / tiebaprime://open 原始深链字符串并派发到对应应用内页面 */
export function openMobileDeepLink(raw: string): void {
  const trimmed = raw.trim();
  if (!trimmed) return;
  const isResourceLink = /^tiebaprime:\/\/\/?(?:forum|thread|user)\/[^/?#]/i.test(trimmed);
  if (
    trimmed.startsWith('tiebaprime://open?url=') ||
    ((isResourceLink || !trimmed.startsWith('tiebaprime:')) && isTiebaLink(trimmed))
  ) {
    void openTiebaLink(trimmed, { source: 'native' });
    return;
  }
  if (trimmed.startsWith('{')) {
    try {
      const parsed = JSON.parse(trimmed) as Record<string, unknown>;
      if (parsed && typeof parsed === 'object') {
        openNotification(parsed);
        return;
      }
    } catch {
      /* fallback to URI parsing */
    }
  }
  try {
    const url = new URL(trimmed);
    if (url.protocol === 'tiebaprime:') {
      const params: Record<string, unknown> = {};
      url.searchParams.forEach((v, k) => {
        params[k] = v;
      });
      const kind =
        (typeof params.kind === 'string' && params.kind) ||
        (typeof params.target === 'string' && params.target) ||
        (typeof params.page === 'string' && params.page) ||
        url.pathname.replace(/^\/+/, '') ||
        'inbox';
      openDeepLink(kind, params);
      return;
    }
  } catch {
    /* fallback below */
  }
  openDeepLink(trimmed, {});
}

export async function recover(target: { fid: number; tid: number; pid?: number | null }): Promise<void> {
  try {
    await api.recoverContent({ account_id: null, ...target });
    ui.toast('已恢复', 'success');
  } catch (error) {
    ui.toast(errorText(error), 'danger');
  }
}

export async function copyText(text: string, done = '已复制'): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
    ui.toast(done, 'success');
    return;
  } catch {
    // 非 HTTPS 或受限 WebView 降级到 execCommand
  }
  try {
    const area = document.createElement('textarea');
    area.value = text;
    area.setAttribute('readonly', '');
    area.style.position = 'fixed';
    area.style.opacity = '0';
    area.style.pointerEvents = 'none';
    document.body.appendChild(area);
    area.select();
    const ok = document.execCommand('copy');
    area.remove();
    if (ok) {
      ui.toast(done, 'success');
      return;
    }
  } catch {
    // 忽略兜底失败
  }
  ui.toast('复制失败，请手动选择', 'danger');
}

/** 将 Blob 转为纯 Base64 字符串（不含 data:...;base64, 前缀） */
export function blobToBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === 'string' ? reader.result : '';
      const comma = result.indexOf(',');
      resolve(comma >= 0 ? result.slice(comma + 1) : result);
    };
    reader.onerror = () => reject(reader.error ?? new Error('读取文件数据失败'));
    reader.readAsDataURL(blob);
  });
}

/**
 * 跨平台保存二进制/文本文件：
 * - Android 移动壳通过原生 MediaStore（相册/下载目录）或系统分享保存，避免 Android WebView 中 `<a download="blob:...">` 静默失效；
 * - 桌面端与浏览器走标准 `<a download>`。
 * 返回移动端保存位置说明；桌面/浏览器返回 null。
 */
export async function saveBlob(
  name: string,
  blob: Blob,
  mimeOverride?: string,
): Promise<string | null> {
  const mime = mimeOverride || blob.type || 'application/octet-stream';
  if (mobile.available) {
    const base64 = await blobToBase64(blob);
    const saved = await mobile.saveFile(name, mime, base64);
    return saved.location || null;
  }
  const href = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = href;
  link.download = name;
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(href), 10_000);
  return null;
}

export function saveFile(name: string, href: string): void {
  if (mobile.available && href.startsWith('data:')) {
    const comma = href.indexOf(',');
    if (comma > 5) {
      const header = href.slice(5, comma);
      const mime = header.split(';')[0] || 'application/octet-stream';
      const isBase64 = header.toLowerCase().includes(';base64');
      const payload = href.slice(comma + 1);
      const b64 = isBase64
        ? payload
        : btoa(unescape(encodeURIComponent(decodeURIComponent(payload))));
      void mobile.saveFile(name, mime, b64).catch((err) => {
        ui.toast(err instanceof Error ? err.message : '保存文件失败', 'danger');
      });
      return;
    }
  }
  const link = document.createElement('a');
  link.href = href;
  link.download = name;
  document.body.appendChild(link);
  link.click();
  link.remove();
}

export function saveJson(name: string, value: unknown): void {
  const blob = new Blob([JSON.stringify(value, null, 2)], { type: 'application/json' });
  void saveBlob(name, blob, 'application/json')
    .then((location) => {
      if (location) ui.toast(`已保存到${location}`, 'success');
    })
    .catch((err) => {
      ui.toast(err instanceof Error ? err.message : '导出失败', 'danger');
    });
}

export { webUrl };
