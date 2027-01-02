import { api } from '../api';
import { desktop } from '../desktop-bridge';
import { getBeijingDateKey } from '../utils/beijing-date';
import type {
  BatchPlanProgress,
  ForumSyncProgressEvent,
  SignAccountStatus,
  SignProgressEvent,
  ThreadBumpTask,
} from '../types';
import { events } from './events';
import { ui } from './ui.svelte';

export interface ArchiveSyncProgressState {
  tid: number;
  added_posts: number;
  floor: number;
  page: number;
  done: boolean;
}

/** 实时非阻塞进度状态（登录后台同步 / 一键签到 / 批量清理） */
class ProgressStore {
  forumSync = $state<ForumSyncProgressEvent | null>(null);
  /** 用户主动点击手动同步的账号；只有它才在对应设置/吧务页面内展示轻量同步状态 */
  manualForumSyncAccountId = $state<string | null>(null);
  signProgress = $state<SignProgressEvent | null>(null);
  signRunning = $state(false);
  /** 当前内存签到状态归属的北京时间自然日（YYYY-MM-DD），跨日自动清零 */
  signDateCst = $state<string>(getBeijingDateKey());
  /** 每个贴吧（fid）的实时签到状态，供进吧网格与顶部足迹即时亮绿勾 */
  signForumStatuses = $state<Record<number, string>>({});
  signStatuses = $state<SignAccountStatus[]>([]);
  signLoading = $state(false);
  batchPlans = $state<Record<string, BatchPlanProgress>>({});
  activeBatchPlan = $state<BatchPlanProgress | null>(null);
  threadBumps = $state<Record<string, ThreadBumpTask>>({});
  archiveSync = $state<Record<number, ArchiveSyncProgressState>>({});
  #forumFadeTimer: ReturnType<typeof setTimeout> | null = null;
  #signFadeTimer: ReturnType<typeof setTimeout> | null = null;
  #batchFadeTimer: ReturnType<typeof setTimeout> | null = null;
  #archiveFadeTimers = new Map<number, ReturnType<typeof setTimeout>>();
  #bound = false;

  readonly signSummary = $derived.by(() => {
    const todayCst = this.signDateCst || getBeijingDateKey();
    const rows = this.signStatuses.filter((r) => !r.sign_date_cst || r.sign_date_cst === todayCst);
    if (!rows.length) return null;
    const total = rows.reduce((s, r) => s + r.total_forums, 0);
    const signed = rows.reduce((s, r) => s + r.signed_count + r.already_signed_count, 0);
    const failed = rows.reduce((s, r) => s + r.failed_count, 0);
    const pending = rows.reduce((s, r) => s + r.pending_count, 0);
    return { total, signed, failed, pending, dateCst: todayCst };
  });

  /**
   * 核对当前内存签到状态是否仍属于指定北京自然日；一旦跨日立即清空昨日已签映射与进度，
   * 彻底杜绝应用隔夜驻留后仍展示昨日“已签 175/175”的假象。
   */
  ensureSignDateCurrent(dateCst: string = getBeijingDateKey()): boolean {
    if (this.signDateCst === dateCst) return false;
    this.signDateCst = dateCst;
    this.signForumStatuses = {};
    this.signProgress = null;
    this.signRunning = false;
    this.signStatuses = this.signStatuses.filter((s) => s.sign_date_cst === dateCst);
    if (this.#signFadeTimer) {
      clearTimeout(this.#signFadeTimer);
      this.#signFadeTimer = null;
    }
    return true;
  }

  bind(onForumSyncDone: () => void): void {
    if (this.#bound) return;
    this.#bound = true;

    events.on('forum_sync_progress', (ev) => {
      this.forumSync = ev;
      if (this.#forumFadeTimer) {
        clearTimeout(this.#forumFadeTimer);
        this.#forumFadeTimer = null;
      }
      if (ev.done) {
        onForumSyncDone();
        this.#forumFadeTimer = setTimeout(() => {
          this.forumSync = null;
          this.manualForumSyncAccountId = null;
          this.#forumFadeTimer = null;
        }, 2600);
      }
    });

    events.on('sign_progress', (ev) => {
      const evDate = ev.sign_date_cst || getBeijingDateKey();
      if (evDate < this.signDateCst) return;
      this.ensureSignDateCurrent(evDate);
      this.signProgress = ev;
      if (ev.current_fid !== null && ev.current_fid !== undefined) {
        const fid = Number(ev.current_fid);
        if (fid > 0) {
          this.signForumStatuses = { ...this.signForumStatuses, [fid]: ev.status };
        }
      }
      if (this.#signFadeTimer) {
        clearTimeout(this.#signFadeTimer);
        this.#signFadeTimer = null;
      }
      const finished =
        Boolean(ev.stopped_reason) ||
        ev.total === 0 ||
        (ev.total > 0 && ev.done >= ev.total);
      if (finished) {
        this.signRunning = false;
        void this.loadSignStatus();
        this.#signFadeTimer = setTimeout(() => {
          this.signProgress = null;
          this.#signFadeTimer = null;
        }, 3200);
      } else {
        this.signRunning = true;
      }
    });

    events.on('batch_plan_progress', (ev) => {
      this.batchPlans = { ...this.batchPlans, [ev.plan_id]: ev };
      this.activeBatchPlan = ev;
      if (this.#batchFadeTimer) {
        clearTimeout(this.#batchFadeTimer);
        this.#batchFadeTimer = null;
      }
      if (ev.status !== 'running') {
        this.#batchFadeTimer = setTimeout(() => {
          if (this.activeBatchPlan?.plan_id === ev.plan_id) this.activeBatchPlan = null;
          this.#batchFadeTimer = null;
        }, 3500);
      }
    });

    events.on('thread_bump_updated', (task) => {
      const prevStatus = this.threadBumps[task.id]?.status;
      this.threadBumps = { ...this.threadBumps, [task.id]: task };
      if (task.status.startsWith('halted_') && prevStatus !== task.status) {
        const title = task.thread_title || '帖子';
        const suffix = task.last_error ? `（${task.last_error}）` : '，请前往维护计划处理';
        ui.toast(`定时维护已自动暂停：「${title}」${suffix}`, 'info');
      }
    });

    events.on('archive_sync_progress', (ev) => {
      this.archiveSync = { ...this.archiveSync, [ev.tid]: ev };
      const prevTimer = this.#archiveFadeTimers.get(ev.tid);
      if (prevTimer) {
        clearTimeout(prevTimer);
        this.#archiveFadeTimers.delete(ev.tid);
      }
      if (ev.done) {
        const timer = setTimeout(() => {
          const next = { ...this.archiveSync };
          delete next[ev.tid];
          this.archiveSync = next;
          this.#archiveFadeTimers.delete(ev.tid);
        }, 2600);
        this.#archiveFadeTimers.set(ev.tid, timer);
      }
    });
  }

  async loadSignStatus(): Promise<SignAccountStatus[]> {
    this.signLoading = true;
    try {
      const list = await api.sign.status();
      const todayCst = list[0]?.sign_date_cst || getBeijingDateKey();
      this.ensureSignDateCurrent(todayCst);
      this.signStatuses = list;
      if (
        !this.signRunning &&
        list.length > 0 &&
        list.every((s) => s.signed_count + s.already_signed_count === 0)
      ) {
        const next: Record<number, string> = {};
        for (const [k, st] of Object.entries(this.signForumStatuses)) {
          if (st !== 'success' && st !== 'already_signed') {
            next[Number(k)] = st;
          }
        }
        this.signForumStatuses = next;
      }
      const sum = this.signSummary;
      if (sum && list.length > 0) {
        void desktop.updateTraySignSummary({
          loggedIn: true,
          signed: sum.signed,
          total: sum.total,
          lastCheckedAt: new Date().toISOString(),
        });
      } else {
        void desktop.updateTraySignSummary({
          loggedIn: false,
          signed: 0,
          total: 0,
        });
      }
      return list;
    } catch {
      return this.signStatuses;
    } finally {
      this.signLoading = false;
    }
  }

  setSignRunning(running: boolean): void {
    this.signRunning = running;
  }

  /** 将今日快照或轮询拉取的各吧签到结果合并到实时状态表，严格丢弃非今日日志，并在完成时安全解除签到中状态 */
  reconcileSignSnapshot(
    items: Array<{ fid: number; status: string; sign_date_cst?: string }>,
    options?: { total?: number; done?: boolean; dateCst?: string; replace?: boolean },
  ): void {
    const todayCst = options?.dateCst || getBeijingDateKey();
    this.ensureSignDateCurrent(todayCst);
    let changed = Boolean(options?.replace && Object.keys(this.signForumStatuses).length > 0);
    const next: Record<number, string> = options?.replace ? {} : { ...this.signForumStatuses };
    let completedCount = 0;
    for (const item of items) {
      if (item.sign_date_cst && item.sign_date_cst !== todayCst) continue;
      const fid = Number(item.fid);
      if (fid <= 0 || !item.status) continue;
      if (
        item.status === 'success' ||
        item.status === 'already_signed' ||
        item.status === 'failed' ||
        item.status === 'risk_control' ||
        item.status === 'auth_expired'
      ) {
        completedCount += 1;
      }
      if (next[fid] !== item.status) {
        next[fid] = item.status;
        changed = true;
      }
    }
    if (changed) {
      this.signForumStatuses = next;
    }
    const total = options?.total ?? 0;
    if (options?.done || (total > 0 && completedCount >= total)) {
      this.signRunning = false;
      if (this.#signFadeTimer) {
        clearTimeout(this.#signFadeTimer);
        this.#signFadeTimer = null;
      }
      if (this.signProgress) {
        const finalTotal = Math.max(this.signProgress.total, total);
        this.signProgress = {
          ...this.signProgress,
          total: finalTotal,
          done: Math.max(this.signProgress.done, completedCount, finalTotal),
        };
        this.#signFadeTimer = setTimeout(() => {
          this.signProgress = null;
          this.#signFadeTimer = null;
        }, 3200);
      }
    }
  }

  dismissForumSync(): void {
    this.forumSync = null;
    this.manualForumSyncAccountId = null;
  }

  /** 手动同步关注贴吧与吧务身份（仅由用户在账号管理 / 吧务工作台主动触发） */
  beginManualForumSync(accountId: string): void {
    this.manualForumSyncAccountId = accountId;
    this.forumSync = null;
  }

  /** 手动同步的轻量文案，日常后台同步不展示 */
  forumSyncText(accountId: string): string {
    const sync = this.forumSync;
    if (!sync || this.manualForumSyncAccountId !== accountId) return '';
    if (sync.done) {
      if (sync.phase === 'failed') return sync.message || '同步未完成，可稍后重试';
      return `已同步 ${sync.followed} 个关注吧${sync.managed > 0 ? `，识别 ${sync.managed} 个管辖吧` : ''}`;
    }
    if (sync.total_to_check > 0) return `正在同步关注贴吧与吧务身份 ${sync.checked}/${sync.total_to_check}…`;
    return sync.message || '正在同步关注贴吧与吧务身份…';
  }

  dismissSignProgress(): void {
    this.signProgress = null;
  }

  dismissBatchPlan(): void {
    if (this.#batchFadeTimer) {
      clearTimeout(this.#batchFadeTimer);
      this.#batchFadeTimer = null;
    }
    this.activeBatchPlan = null;
  }

  reset(): void {
    if (this.#forumFadeTimer) clearTimeout(this.#forumFadeTimer);
    if (this.#signFadeTimer) clearTimeout(this.#signFadeTimer);
    if (this.#batchFadeTimer) clearTimeout(this.#batchFadeTimer);
    for (const timer of this.#archiveFadeTimers.values()) clearTimeout(timer);
    this.#archiveFadeTimers.clear();
    this.forumSync = null;
    this.manualForumSyncAccountId = null;
    this.signProgress = null;
    this.signRunning = false;
    this.signDateCst = getBeijingDateKey();
    this.signForumStatuses = {};
    this.signStatuses = [];
    this.batchPlans = {};
    this.activeBatchPlan = null;
    this.threadBumps = {};
    this.archiveSync = {};
  }
}

export const progress = new ProgressStore();
