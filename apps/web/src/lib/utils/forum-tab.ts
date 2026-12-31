/** 贴吧标签页键与按吧名直开（未关注吧只读直达，不强弹关注弹窗）的纯工具函数 */

export interface ForumNameCandidate {
  fid: number;
  fname: string;
}

export function normalizeForumLookupName(raw: string): string {
  return raw.trim().replace(/吧$/, '').trim().toLowerCase();
}

export function forumTabKey(fid: number, fname?: string): string {
  if (Number.isFinite(fid) && fid > 0) return `forum:${fid}`;
  const normalized = normalizeForumLookupName(fname ?? '');
  return normalized ? `forum:name:${normalized}` : 'forum:0';
}

export function matchForumByExactName<T extends ForumNameCandidate>(
  items: readonly T[],
  raw: string,
): T | undefined {
  const clean = raw.trim().replace(/吧$/, '').trim();
  if (!clean) return undefined;
  const lower = clean.toLowerCase();
  return (
    items.find((f) => f.fid > 0 && f.fname.trim().replace(/吧$/, '').trim() === clean) ??
    items.find((f) => f.fid > 0 && normalizeForumLookupName(f.fname) === lower)
  );
}

/**
 * 解析按吧名打开时的最终目标：
 * 1) 优先命中本地已知/关注贴吧；
 * 2) 其次命中远程搜索的精确同名贴吧；
 * 3) 最后直接以 fid=0 + fname 只读打开（由后端 /c/f/frs/page 解析真实 fid），绝不强弹 BindForumDialog。
 */
export async function resolveForumOpenTarget<
  TLocal extends ForumNameCandidate,
  TRemote extends ForumNameCandidate,
>(
  raw: string,
  localForums: readonly TLocal[],
  searchForums: (query: string) => Promise<{ items: readonly TRemote[] }>,
): Promise<{ fid: number; fname: string; matched?: TLocal | TRemote } | null> {
  const clean = raw.trim().replace(/吧$/, '').trim();
  if (!clean) return null;
  const local = matchForumByExactName(localForums, clean);
  if (local) return { fid: local.fid, fname: local.fname, matched: local };
  try {
    const res = await searchForums(clean);
    const exact = matchForumByExactName(res.items, clean);
    if (exact) return { fid: exact.fid, fname: exact.fname, matched: exact };
  } catch {
    // 搜吧失败或离线时直接降级到 fid=0 + fname 只读进吧
  }
  return { fid: 0, fname: clean };
}
