/**
 * 搜索页分栏结果状态与请求版本号切换工具。
 * 每次提交新关键词时立刻递增全部版本号、清空旧列表并进入 loading 态，
 * 防止新关键词的高亮被错误套用在上一轮未清理的旧列表上，也防止乱序回包覆盖新结果。
 */

export interface SearchBucketsState<F, P, U> {
  activeQuery: string;
  forumSeq: number;
  postSeq: number;
  userSeq: number;
  forumItems: F[];
  forumsLoading: boolean;
  forumsError: string | null;
  forumsLoaded: boolean;
  postItems: P[];
  postPage: number;
  postHasMore: boolean;
  postsLoading: boolean;
  postsLoadingMore: boolean;
  postsError: string | null;
  postsLoaded: boolean;
  userItems: U[];
  usersLoading: boolean;
  usersError: string | null;
  usersLoaded: boolean;
}

export function createInitialSearchBuckets<F, P, U>(): SearchBucketsState<F, P, U> {
  return {
    activeQuery: '',
    forumSeq: 0,
    postSeq: 0,
    userSeq: 0,
    forumItems: [],
    forumsLoading: false,
    forumsError: null,
    forumsLoaded: false,
    postItems: [],
    postPage: 1,
    postHasMore: false,
    postsLoading: false,
    postsLoadingMore: false,
    postsError: null,
    postsLoaded: false,
    userItems: [],
    usersLoading: false,
    usersError: null,
    usersLoaded: false,
  };
}

/**
 * 重置三类搜索结果；当 `nextQuery` 非空且 `loading` 为 true 时，
 * 会立即清空旧结果并进入新一轮请求周期（版本号统一 +1）。
 */
export function transitionSearchBuckets<F, P, U>(
  prev: SearchBucketsState<F, P, U>,
  nextQuery: string,
  loading: boolean,
): SearchBucketsState<F, P, U> {
  return {
    activeQuery: nextQuery,
    forumSeq: prev.forumSeq + 1,
    postSeq: prev.postSeq + 1,
    userSeq: prev.userSeq + 1,
    forumItems: [],
    forumsLoading: loading,
    forumsError: null,
    forumsLoaded: false,
    postItems: [],
    postPage: 1,
    postHasMore: false,
    postsLoading: loading,
    postsLoadingMore: false,
    postsError: null,
    postsLoaded: false,
    userItems: [],
    usersLoading: loading,
    usersError: null,
    usersLoaded: false,
  };
}
