import { api, type ThreadPostSort } from '$lib/api';
import type { ReplyTarget } from '$lib/components/browse/ReplyComposerSheet.svelte';
import { data } from '$lib/stores/data.svelte';
import { swrCache } from '$lib/stores/swr-cache';
import { ui } from '$lib/stores/ui.svelte';
import type { CommentItem, PostItem, ThreadDetail } from '$lib/types';
import { formatActionError } from '$lib/utils/error';
import { displayName } from '$lib/utils/format';
import { buildSelfAuthor, replyTargetKey, type FailedReplyState } from './thread-helpers';
import {
  applyAppendOptimisticComment,
  applyAppendOptimisticPost,
  applyRemoveOptimisticComment,
  applyRemoveOptimisticPost,
  applyReplaceOptimisticComment,
  applyReplaceOptimisticPost,
  mergeSyncedReplyPosts,
} from './thread-mutations';

export class ThreadReplyController {
  agreedMap = $state<Record<string, boolean>>({});
  agreeDeltaMap = $state<Record<string, number>>({});
  agreeBusyMap = $state<Record<string, boolean>>({});
  replyOpen = $state(false);
  replyTarget = $state<ReplyTarget>({ mode: 'thread' });
  replyBusy = $state(false);
  replyDrafts = $state<Record<string, string>>({});
  replyError = $state<string | null>(null);
  replyNeedsCaptcha = $state(false);
  failedReply = $state<FailedReplyState | null>(null);
  sendingReplyPreview = $state<string | null>(null);
  pendingReplyIds = $state<Record<number, boolean>>({});
  commentRefreshSeq = $state<Record<number, number>>({});
  commentsSheetPost = $state<PostItem | null>(null);
  private optimisticReplySeq = 0;

  constructor(private readonly ctx: {
    getTid: () => number;
    getTabFid: () => number | undefined;
    getDetail: () => ThreadDetail | null;
    setDetail: (next: ThreadDetail) => void;
    setOpPost: (next: PostItem) => void;
    getPage: () => number;
    getLzOnly: () => boolean;
    getSort: () => ThreadPostSort;
    getSeq: () => number;
    getSeedFname: () => string;
    getAccountId: () => string | undefined;
  }) {}

  get currentReplyKey() {
    return replyTargetKey(this.ctx.getTid(), this.replyTarget);
  }

  setDraft(key: string, text: string) {
    if (!text) {
      if (!(key in this.replyDrafts)) return;
      const next = { ...this.replyDrafts };
      delete next[key];
      this.replyDrafts = next;
      return;
    }
    if (this.replyDrafts[key] === text) return;
    this.replyDrafts = { ...this.replyDrafts, [key]: text };
  }

  resetForTid() {
    this.agreedMap = {};
    this.agreeDeltaMap = {};
    this.agreeBusyMap = {};
    this.replyOpen = false;
    this.replyError = null;
    this.replyNeedsCaptcha = false;
    this.failedReply = null;
    this.sendingReplyPreview = null;
    this.commentRefreshSeq = {};
    this.commentsSheetPost = null;
  }

  agreeCountOf(key: string, base: number): number {
    return Math.max(0, base + (this.agreeDeltaMap[key] ?? 0));
  }

  private ensureLoggedIn(message: string): boolean {
    if (this.ctx.getAccountId()) return true;
    ui.toast(message, 'info');
    ui.openLogin();
    return false;
  }

  openReply(target: ReplyTarget, initialText?: string) {
    const thread = this.ctx.getDetail()?.thread;
    if (!thread || !this.ensureLoggedIn('请先登录贴吧账号后再回复')) return;
    this.replyTarget = target;
    if (initialText !== undefined && initialText.length > 0) {
      this.setDraft(replyTargetKey(thread.tid, target), initialText);
    }
    this.replyError = null;
    this.replyNeedsCaptcha = false;
    this.replyOpen = true;
  }

  openReplyFloor(post: PostItem) {
    this.openReply({
      mode: 'floor',
      authorName: displayName(post.author),
      floor: post.floor,
      pid: post.pid,
      excerpt: post.content.trim().slice(0, 80),
    });
  }

  openReplyComment(post: PostItem, comment: CommentItem) {
    this.openReply({
      mode: 'comment',
      authorName: displayName(comment.author),
      floor: post.floor,
      pid: post.pid,
      replyUid: comment.author.user_id > 0 ? comment.author.user_id : undefined,
      excerpt: comment.content.trim().slice(0, 80),
    });
  }

  async toggleAgree(key: string, pid: number, isComment = false) {
    const thread = this.ctx.getDetail()?.thread;
    if (!thread || this.agreeBusyMap[key] || !this.ensureLoggedIn('请先登录贴吧账号后再点赞')) return;
    const wasAgreed = Boolean(this.agreedMap[key]);
    const prevDelta = this.agreeDeltaMap[key] ?? 0;
    const nextAgreed = !wasAgreed;
    this.agreedMap = { ...this.agreedMap, [key]: nextAgreed };
    this.agreeDeltaMap = { ...this.agreeDeltaMap, [key]: prevDelta + (nextAgreed ? 1 : -1) };
    this.agreeBusyMap = { ...this.agreeBusyMap, [key]: true };
    try {
      const res = await api.agreeThread(thread.tid, {
        account_id: this.ctx.getAccountId() ?? null,
        fid: thread.fid,
        pid: pid > 0 ? pid : 0,
        is_comment: isComment,
        cancel: wasAgreed,
      });
      if (res.agreed !== nextAgreed) {
        this.agreedMap = { ...this.agreedMap, [key]: res.agreed };
        this.agreeDeltaMap = { ...this.agreeDeltaMap, [key]: prevDelta + (res.agreed === wasAgreed ? 0 : res.agreed ? 1 : -1) };
      }
    } catch (e) {
      this.agreedMap = { ...this.agreedMap, [key]: wasAgreed };
      this.agreeDeltaMap = { ...this.agreeDeltaMap, [key]: prevDelta };
      ui.toast(formatActionError(wasAgreed ? '取消点赞失败' : '点赞失败', e), 'danger');
    } finally {
      this.agreeBusyMap = { ...this.agreeBusyMap, [key]: false };
    }
  }

  private syncCommentsCache(targetPidVal: number, updater: (items: CommentItem[]) => CommentItem[]) {
    const cached = swrCache.getComments(this.ctx.getTid(), targetPidVal);
    if (cached) swrCache.setComments(this.ctx.getTid(), targetPidVal, { ...cached, items: updater(cached.items) });
  }

  /** 删除楼中楼回复后同步更新当前楼层预览、计数、已打开抽屉与缓存 */
  markCommentDeleted(targetPidVal: number, cid: number) {
    const detail = this.ctx.getDetail();
    if (detail) {
      let updatedFloor: PostItem | null = null;
      const posts = detail.posts.map((p) => {
        if (p.pid !== targetPidVal) return p;
        const filtered = p.comments.filter((c) => c.cid !== cid);
        updatedFloor = {
          ...p,
          sub_comment_num: Math.max(0, (p.sub_comment_num || 0) - 1),
          comments: filtered,
        };
        return updatedFloor;
      });
      this.ctx.setDetail({ ...detail, posts });
      if (updatedFloor && this.commentsSheetPost?.pid === targetPidVal) {
        this.commentsSheetPost = updatedFloor;
      }
    } else if (this.commentsSheetPost?.pid === targetPidVal) {
      this.commentsSheetPost = {
        ...this.commentsSheetPost,
        sub_comment_num: Math.max(0, (this.commentsSheetPost.sub_comment_num || 0) - 1),
        comments: this.commentsSheetPost.comments.filter((c) => c.cid !== cid),
      };
    }
    swrCache.invalidateComments(this.ctx.getTid(), targetPidVal);
  }

  private clearPendingReplyId(tempId: number) {
    if (!(tempId in this.pendingReplyIds)) return;
    const next = { ...this.pendingReplyIds };
    delete next[tempId];
    this.pendingReplyIds = next;
  }

  private rollbackOptimistic(
    tempId: number,
    post: PostItem | null,
    comment: { pid: number; item: CommentItem } | null,
  ) {
    const detail = this.ctx.getDetail();
    if (comment && detail) {
      const next = applyRemoveOptimisticComment(detail, comment.pid, tempId);
      this.ctx.setDetail(next.detail);
      if (next.updatedFloor && this.commentsSheetPost?.pid === comment.pid) this.commentsSheetPost = next.updatedFloor;
      this.syncCommentsCache(comment.pid, (items) => items.filter((c) => c.cid !== tempId));
    }
    const latest = this.ctx.getDetail();
    if (post && latest) {
      const next = applyRemoveOptimisticPost(latest, tempId);
      if (next) this.ctx.setDetail(next);
    }
  }

  private async silentSyncAfterReply(
    tid: number,
    syncPage: number,
    optimisticPost: PostItem | null,
    optimisticComment: { pid: number; item: CommentItem } | null,
  ) {
    const startSeq = this.ctx.getSeq();
    const sort = this.ctx.getSort();
    const isDesc = sort === 'desc';
    const isAsc = sort === 'asc';
    try {
      const fresh = await api.thread(tid, {
        fid: this.ctx.getTabFid(),
        page: syncPage,
        lzOnly: this.ctx.getLzOnly(),
        sort,
        forceRefresh: true,
      });
      if (startSeq !== this.ctx.getSeq() || this.ctx.getTid() !== tid || this.ctx.getPage() !== syncPage) return;
      const mergedPosts = mergeSyncedReplyPosts(fresh.posts, isDesc || sort === 'hot', optimisticPost, optimisticComment);
      const nextDetail: ThreadDetail = { ...fresh, posts: mergedPosts };
      this.ctx.setDetail(nextDetail);
      const foundOp = nextDetail.posts.find((p) => p.floor === 1);
      if (foundOp) this.ctx.setOpPost(foundOp);
      if (this.commentsSheetPost) {
        const latestFloor = nextDetail.posts.find((p) => p.pid === this.commentsSheetPost?.pid);
        if (latestFloor) this.commentsSheetPost = latestFloor;
      }
      if (isAsc) swrCache.setThread(tid, syncPage, this.ctx.getLzOnly(), nextDetail);
    } catch {
      // 静默同步失败不打断当前阅读与已乐观上屏的内容
    }
  }

  async submit(content: string, overrideTarget?: ReplyTarget) {
    const detail = this.ctx.getDetail();
    const thread = detail?.thread;
    if (!detail || !thread || this.replyBusy || !this.ensureLoggedIn('请先登录贴吧账号后再回复')) return;
    const trimmed = content.trim();
    if (!trimmed) return;
    const target = overrideTarget ? { ...overrideTarget } : { ...this.replyTarget };
    const currentTid = thread.tid;
    const draftKey = replyTargetKey(currentTid, target);
    const currentFid = thread.fid;
    const currentFname = thread.fname || this.ctx.getSeedFname() || '';
    const currentPage = this.ctx.getPage();
    const sort = this.ctx.getSort();
    const isAsc = sort === 'asc';
    const insertAtTop = sort !== 'asc';
    const lzOnly = this.ctx.getLzOnly();
    const accountId = this.ctx.getAccountId();
    const isFloorOrComment = target.mode !== 'thread';
    const quoteId = isFloorOrComment && target.pid && target.pid > 0 ? target.pid : null;
    const floorNum = isFloorOrComment && target.floor && target.floor > 0 ? target.floor : null;
    const replyUid = target.mode === 'comment' && target.replyUid && target.replyUid > 0 ? target.replyUid : null;
    const targetPidForRefresh = isFloorOrComment ? (target.pid ?? 0) : 0;
    const nowSec = Math.floor(Date.now() / 1000);
    const acc = (accountId ? data.accounts.value.find((a) => a.id === accountId) : null) ?? data.defaultAccount;
    const selfAuthor = buildSelfAuthor(acc);
    const tempId = -(Date.now() * 100 + ++this.optimisticReplySeq);
    let optimisticPost: PostItem | null = null;
    let optimisticComment: { pid: number; item: CommentItem } | null = null;

    this.replyBusy = true;
    this.replyOpen = false;
    this.replyError = null;
    this.replyNeedsCaptcha = false;
    this.setDraft(draftKey, '');
    this.failedReply = null;
    this.sendingReplyPreview = null;
    this.pendingReplyIds = { ...this.pendingReplyIds, [tempId]: true };

    if (targetPidForRefresh > 0) {
      const newComment: CommentItem = {
        cid: tempId,
        pid: targetPidForRefresh,
        tid: currentTid,
        author: selfAuthor,
        content: trimmed,
        create_time: nowSec,
        reply_to_portrait: null,
        reply_to_name: target.mode === 'comment' ? (target.authorName ?? null) : null,
        badges: [],
      };
      optimisticComment = { pid: targetPidForRefresh, item: newComment };
      const res = applyAppendOptimisticComment(detail, targetPidForRefresh, newComment);
      this.ctx.setDetail(res.detail);
      if (isAsc) swrCache.setThread(res.detail.thread.tid, currentPage, lzOnly, res.detail);
      if (res.updatedFloor && this.commentsSheetPost?.pid === targetPidForRefresh) this.commentsSheetPost = res.updatedFloor;
      this.syncCommentsCache(targetPidForRefresh, (items) => (items.some((c) => c.cid === tempId) ? items : [...items, newComment]));
      this.commentRefreshSeq = { ...this.commentRefreshSeq, [targetPidForRefresh]: (this.commentRefreshSeq[targetPidForRefresh] ?? 0) + 1 };
    } else {
      const maxFloor = detail.posts.reduce((m, p) => Math.max(m, p.floor), 1);
      optimisticPost = {
        pid: tempId,
        tid: currentTid,
        fid: currentFid,
        floor: maxFloor + 1,
        author: selfAuthor,
        content: trimmed,
        images: [],
        videos: [],
        create_time: nowSec,
        agree_num: 0,
        sub_comment_num: 0,
        comments: [],
        is_thread_author: Boolean(thread.author.portrait && selfAuthor.portrait && thread.author.portrait === selfAuthor.portrait),
        badges: [],
        display_mode: 'normal',
      };
      const next = applyAppendOptimisticPost(detail, optimisticPost, insertAtTop);
      if (next) {
        this.ctx.setDetail(next);
        if (isAsc) swrCache.setThread(next.thread.tid, currentPage, lzOnly, next);
      }
    }

    try {
      const res = await api.replyThread(currentTid, {
        account_id: accountId ?? null,
        fid: currentFid,
        fname: currentFname,
        content: trimmed,
        quote_id: quoteId,
        floor_num: floorNum,
        reply_uid: replyUid,
      });
      this.clearPendingReplyId(tempId);
      if (res.needs_captcha) {
        this.rollbackOptimistic(tempId, optimisticPost, optimisticComment);
        const msg = res.message || '当前需要完成安全验证';
        this.setDraft(draftKey, trimmed);
        this.replyNeedsCaptcha = true;
        this.replyError = `${msg}（可关闭此面板后点击下方按钮前往网页完成验证）`;
        this.failedReply = { target, content: trimmed, error: msg };
        ui.toast(msg, 'danger');
        return;
      }
      const curDetail = this.ctx.getDetail();
      if (optimisticComment && res.pid && res.pid > 0 && curDetail) {
        const replaced = applyReplaceOptimisticComment(curDetail, optimisticComment.pid, tempId, res.pid);
        if (replaced) {
          this.ctx.setDetail(replaced.detail);
          if (replaced.updatedFloor && this.commentsSheetPost?.pid === optimisticComment.pid) {
            this.commentsSheetPost = replaced.updatedFloor;
          }
          this.syncCommentsCache(optimisticComment.pid, (items) =>
            items.map((c) => (c.cid === tempId ? { ...c, cid: res.pid! } : c)),
          );
        }
        optimisticComment = { pid: optimisticComment.pid, item: { ...optimisticComment.item, cid: res.pid } };
      } else if (optimisticPost && res.pid && res.pid > 0 && curDetail) {
        const nextFloor = res.floor && res.floor > 0 ? res.floor : optimisticPost.floor;
        const replaced = applyReplaceOptimisticPost(curDetail, tempId, res.pid, res.floor ?? null);
        if (replaced) this.ctx.setDetail(replaced);
        optimisticPost = { ...optimisticPost, pid: res.pid, floor: nextFloor };
      }
      const syncPage = targetPidForRefresh > 0 ? currentPage : insertAtTop ? 1 : curDetail?.total_pages || currentPage;
      ui.toast('回复已发表', 'success');
      void this.silentSyncAfterReply(currentTid, syncPage, optimisticPost, optimisticComment);
    } catch (e) {
      this.clearPendingReplyId(tempId);
      this.rollbackOptimistic(tempId, optimisticPost, optimisticComment);
      const msg = formatActionError('回复失败', e);
      this.setDraft(draftKey, trimmed);
      this.replyError = msg;
      this.failedReply = { target, content: trimmed, error: msg };
      if (msg) ui.toast(msg, 'danger');
    } finally {
      this.replyBusy = false;
      this.sendingReplyPreview = null;
    }
  }
}
