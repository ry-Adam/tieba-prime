import { api } from '$lib/api';
import { ui } from '$lib/stores/ui.svelte';
import type { BookmarkItem, ThreadDetail } from '$lib/types';
import { formatActionError } from '$lib/utils/error';
import { displayName } from '$lib/utils/format';
import { resolveCurrentVisibleFloor } from './thread-helpers';

export class ThreadBookmarkController {
  bookmark = $state<BookmarkItem | null>(null);
  busy = $state(false);
  bannerDismissed = $state(false);
  private lastSavedFloor = 0;
  private checkedFor = 0;
  private seq = 0;
  private saveTimer: ReturnType<typeof setTimeout> | null = null;

  constructor(
    private readonly getTid: () => number,
    private readonly getDetail: () => ThreadDetail | null,
    private readonly getPage: () => number,
    private readonly getScroller: () => HTMLElement | undefined,
  ) {}

  get isSaved() {
    return this.bookmark !== null;
  }

  get resumeFloor() {
    return this.bookmark && this.bookmark.last_floor > 1 && !this.bannerDismissed
      ? this.bookmark.last_floor
      : null;
  }

  clearTimer() {
    if (this.saveTimer) {
      clearTimeout(this.saveTimer);
      this.saveTimer = null;
    }
  }

  reset() {
    this.clearTimer();
    this.seq += 1;
    this.checkedFor = 0;
    this.bookmark = null;
    this.lastSavedFloor = 0;
  }

  async syncMeta(tid: number) {
    if (this.checkedFor === tid) return;
    this.checkedFor = tid;
    const mySeq = ++this.seq;
    try {
      const list = await api.bookmarks();
      if (mySeq !== this.seq || this.getTid() !== tid) return;
      this.bookmark = list.find((b) => b.tid === tid) ?? null;
      this.lastSavedFloor = this.bookmark?.last_floor ?? 0;
    } catch {
      if (mySeq !== this.seq || this.getTid() !== tid) return;
      this.checkedFor = 0;
    }
  }

  async toggle() {
    const detail = this.getDetail();
    if (!detail || this.busy) return;
    this.busy = true;
    const mySeq = ++this.seq;
    const prev = this.bookmark;
    const prevFloor = this.lastSavedFloor;
    const tid = detail.thread.tid;
    if (prev) {
      this.bookmark = null;
      this.lastSavedFloor = 0;
      ui.toast('已取消收藏', 'success');
      try {
        await api.deleteBookmark(tid);
      } catch (e) {
        if (mySeq === this.seq && this.getTid() === tid) {
          this.bookmark = prev;
          this.lastSavedFloor = prevFloor;
        }
        ui.toast(formatActionError('取消收藏失败', e), 'danger');
      } finally {
        this.busy = false;
      }
      return;
    }
    const optimisticFloor = Math.max(1, resolveCurrentVisibleFloor(this.getScroller()));
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- one-shot timestamp string inside action handler
    const nowIso = new Date().toISOString();
    const payload = {
      tid,
      fid: detail.thread.fid,
      fname: detail.thread.fname,
      title: detail.thread.title,
      author_name: displayName(detail.thread.author),
      author_portrait: detail.thread.author.portrait,
      last_floor: optimisticFloor,
      last_page: this.getPage(),
      note: '',
    };
    this.bookmark = { ...payload, created_at: nowIso, updated_at: nowIso };
    this.lastSavedFloor = optimisticFloor;
    ui.toast('已收藏，阅读进度会自动保存', 'success');
    try {
      const saved = await api.upsertBookmark(payload);
      if (mySeq === this.seq && this.getTid() === tid) {
        this.bookmark = saved;
        this.lastSavedFloor = saved.last_floor;
      }
    } catch (e) {
      if (mySeq === this.seq && this.getTid() === tid) {
        this.bookmark = prev;
        this.lastSavedFloor = prevFloor;
      }
      ui.toast(formatActionError('收藏失败', e), 'danger');
    } finally {
      this.busy = false;
    }
  }

  scheduleFloorSave() {
    const scroller = this.getScroller();
    const detail = this.getDetail();
    if (!this.bookmark || !scroller || !detail || this.saveTimer) return;
    const targetTid = detail.thread.tid;
    const mySeq = this.seq;
    this.saveTimer = setTimeout(() => {
      this.saveTimer = null;
      const curScroller = this.getScroller();
      const curDetail = this.getDetail();
      if (
        mySeq !== this.seq ||
        this.getTid() !== targetTid ||
        !this.bookmark ||
        !curScroller ||
        !curDetail ||
        curDetail.thread.tid !== targetTid
      ) {
        return;
      }
      const currentFloor = resolveCurrentVisibleFloor(curScroller);
      if (currentFloor > 1 && currentFloor !== this.lastSavedFloor) {
        this.lastSavedFloor = currentFloor;
        void api
          .updateBookmark(targetTid, { last_floor: currentFloor, last_page: curDetail.page, note: null })
          .then((next) => {
            if (mySeq === this.seq && this.getTid() === targetTid) this.bookmark = next;
          })
          .catch(() => {});
      }
    }, 1200);
  }
}
