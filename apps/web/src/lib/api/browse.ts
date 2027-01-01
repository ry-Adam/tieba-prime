import type {
  AgreeRequest,
  AgreeResult,
  AuthorBrief,
  BookmarkItem,
  CommentItem,
  Forum,
  ForumFollowRequest,
  ForumFollowResult,
  ForumSearchPage,
  ForumSearchResponse,
  ForumThreadsResponse,
  HotTopicDetail,
  HotTopicItem,
  PersonalizedFeedPage,
  PostItem,
  QuickMuteRequest,
  QuickMuteResult,
  ReadHistoryItem,
  ReplyThreadRequest,
  ReplyThreadResult,
  ThreadDetail,
  ThreadSearchResponse,
  ThreadSearchSort,
  UpdateBookmarkRequest,
  UpsertBookmarkRequest,
} from '../types';
import { del, get, patch, post } from './http';

export type ThreadPostSort = 'asc' | 'desc' | 'hot';

const FALLBACK_AUTHOR: AuthorBrief = {
  user_id: 0,
  tieba_uid: 0,
  portrait: '',
  user_name: '',
  nick_name: '未知用户',
  avatar_url: '',
  level: 0,
  ip_location: '',
  is_bawu: false,
  local_note: null,
};

/** 贴吧协议漂移兜底：接口偶尔返回 author: null 或缺失字段，统一补齐安全默认对象防止渲染崩溃。 */
function normalizeAuthor(raw: Partial<AuthorBrief> | null | undefined): AuthorBrief {
  if (!raw || typeof raw !== 'object') return { ...FALLBACK_AUTHOR };
  return {
    user_id: typeof raw.user_id === 'number' ? raw.user_id : 0,
    tieba_uid: typeof raw.tieba_uid === 'number' ? raw.tieba_uid : 0,
    portrait: typeof raw.portrait === 'string' ? raw.portrait : '',
    user_name: typeof raw.user_name === 'string' ? raw.user_name : '',
    nick_name: typeof raw.nick_name === 'string' ? raw.nick_name : '',
    avatar_url: typeof raw.avatar_url === 'string' ? raw.avatar_url : '',
    level: typeof raw.level === 'number' ? raw.level : 0,
    ip_location: typeof raw.ip_location === 'string' ? raw.ip_location : '',
    is_bawu: Boolean(raw.is_bawu),
    local_note: raw.local_note ?? null,
  };
}

function normalizeComment(comment: CommentItem): CommentItem {
  return {
    ...comment,
    author: normalizeAuthor(comment.author),
    content: typeof comment.content === 'string' ? comment.content : '',
  };
}

function normalizePost(item: PostItem): PostItem {
  return {
    ...item,
    author: normalizeAuthor(item.author),
    content: typeof item.content === 'string' ? item.content : '',
    comments: Array.isArray(item.comments) ? item.comments.map(normalizeComment) : [],
  };
}

function normalizeThread<T extends { author?: Partial<AuthorBrief> | null }>(item: T): T & { author: AuthorBrief } {
  return {
    ...item,
    author: normalizeAuthor(item.author),
  };
}

function normalizeThreadDetail(detail: ThreadDetail): ThreadDetail {
  return {
    ...detail,
    thread: detail.thread ? normalizeThread(detail.thread) : detail.thread,
    posts: Array.isArray(detail.posts) ? detail.posts.map(normalizePost) : [],
  };
}

export const browseApi = {
  // 贴吧与逛贴
  forums: () => get<Forum[]>('/api/forums'),
  verifyForumMod: (fid: number) => post<Forum>(`/api/forums/${fid}/verify-mod`),
  bindForum: (fname: string, accountId?: string | null) =>
    post<Forum>('/api/forums/bind', { fname, account_id: accountId ?? null }),
  updateForum: (
    fid: number,
    body: {
      is_pinned?: boolean;
      patrol_enabled?: boolean;
      active_preset_id?: string | null;
      patrol_interval_secs?: number | null;
    },
  ) => patch<Forum>(`/api/forums/${fid}`, body),
  removeForum: (fid: number) => del(`/api/forums/${fid}`),
  threads: (
    fid: number,
    page: number,
    sort: number,
    accountId?: string | null,
    opts?: {
      goodOnly?: boolean;
      cid?: number | null;
      tabId?: number | null;
      tabType?: number | null;
      tabName?: string | null;
      isGeneralTab?: boolean | null;
      fname?: string;
      timeoutMs?: number;
      forceRefresh?: boolean;
    },
  ) =>
    get<ForumThreadsResponse>(
      `/api/forums/${fid}/threads`,
      {
        page,
        sort,
        account_id: accountId,
        fname: opts?.fname?.trim() || undefined,
        good_only: opts?.goodOnly ? true : undefined,
        cid: opts?.cid && opts.cid > 0 ? opts.cid : undefined,
        tab_id: opts?.tabId && opts.tabId > 0 ? opts.tabId : undefined,
        tab_type: opts?.tabId && opts.tabId > 0 && opts.tabType != null ? opts.tabType : undefined,
        tab_name: opts?.tabId && opts.tabId > 0 && opts.tabName ? opts.tabName : undefined,
        is_general_tab:
          opts?.tabId && opts.tabId > 0 && opts.isGeneralTab != null
            ? opts.isGeneralTab
            : undefined,
        force_refresh: opts?.forceRefresh ? true : undefined,
      },
      opts?.timeoutMs,
    ).then((res) => ({
      ...res,
      items: Array.isArray(res.items) ? res.items.map(normalizeThread) : [],
    })),
  thread: (
    tid: number,
    opts: {
      fid?: number;
      page: number;
      lzOnly: boolean;
      sort?: ThreadPostSort;
      reverse?: boolean;
      locatePid?: number;
      accountId?: string | null;
      forceRefresh?: boolean;
      /** 只读探查（链接标题解析）：后端不写浏览足迹与留档 */
      peek?: boolean;
    },
  ) =>
    get<ThreadDetail>(`/api/threads/${tid}`, {
      fid: opts.fid,
      page: opts.page,
      lz_only: opts.lzOnly ? true : undefined,
      sort: opts.sort ?? (opts.reverse ? 'desc' : undefined),
      reverse: !opts.sort && opts.reverse ? true : undefined,
      locate_pid: opts.locatePid,
      account_id: opts.accountId,
      force_refresh: opts.forceRefresh ? true : undefined,
      peek: opts.peek ? true : undefined,
    }).then(normalizeThreadDetail),
  comments: (tid: number, pid: number, page: number, forceRefresh?: boolean) =>
    get<{ items: CommentItem[]; has_more: boolean }>(`/api/threads/${tid}/posts/${pid}/comments`, {
      page,
      force_refresh: forceRefresh ? true : undefined,
    }).then((res) => ({
      ...res,
      items: Array.isArray(res.items) ? res.items.map(normalizeComment) : [],
    })),

  // 原生搜帖、本地收藏与足迹、1 键屏蔽
  searchThreads: (query: { q: string; fid?: number; sort?: ThreadSearchSort; page?: number }) =>
    get<ThreadSearchResponse>('/api/search/threads', query),
  bookmarks: () => get<BookmarkItem[]>('/api/bookmarks'),
  upsertBookmark: (body: UpsertBookmarkRequest) => post<BookmarkItem>('/api/bookmarks', body),
  updateBookmark: (tid: number, body: UpdateBookmarkRequest) =>
    patch<BookmarkItem>(`/api/bookmarks/${tid}`, body),
  deleteBookmark: (tid: number) => del(`/api/bookmarks/${tid}`),
  readHistory: (limit = 100) => get<ReadHistoryItem[]>('/api/history', { limit }),
  clearReadHistory: () => del('/api/history'),
  quickMute: (body: QuickMuteRequest) => post<QuickMuteResult>('/api/browse/quick-mute', body),

  // 吧内搜索、个性化推荐、发帖、点赞、回复、关注贴吧、热议话题
  searchPosts: (params: {
    word: string;
    fname?: string;
    only_thread?: boolean;
    page?: number;
    rn?: number;
  }) => get<ForumSearchPage>('/api/search/posts', params),
  getPersonalizedFeed: (opts?: { load_type?: number; pn?: number; rn?: number; refresh?: boolean }) =>
    get<PersonalizedFeedPage>('/api/feed/personalized', opts),
  createThread: (
    fid: number,
    body: { fname: string; title: string; content: string; account_id?: string },
  ) =>
    post<{ tid: number; pid: number; fid: number; fname: string; title: string; message: string }>(
      `/api/forums/${fid}/threads`,
      body,
    ),
  agreeThread: (tid: number, body: AgreeRequest) =>
    post<AgreeResult>(`/api/threads/${tid}/agree`, body),
  replyThread: (tid: number, body: ReplyThreadRequest) =>
    post<ReplyThreadResult>(`/api/threads/${tid}/reply`, body),
  setForumFollow: (fid: number, body: ForumFollowRequest) =>
    post<ForumFollowResult>(`/api/forums/${fid}/follow`, body),
  searchForums: (q: string, accountId?: string) =>
    get<ForumSearchResponse>('/api/search/forums', {
      q,
      account_id: accountId || undefined,
    }),
  hotTopics: (opts?: { accountId?: string; forceRefresh?: boolean }) =>
    get<HotTopicItem[]>('/api/hot-topics', {
      account_id: opts?.accountId || undefined,
      force_refresh: opts?.forceRefresh ? true : undefined,
    }),
  hotTopicDetail: (opts: {
    name: string;
    topicId?: number;
    page?: number;
    accountId?: string;
    forceRefresh?: boolean;
  }) =>
    get<HotTopicDetail>('/api/hot-topics/detail', {
      name: opts.name,
      topic_id: opts.topicId || undefined,
      page: opts.page ?? 1,
      account_id: opts.accountId || undefined,
      force_refresh: opts.forceRefresh ? true : undefined,
    }),
};
