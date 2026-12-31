import type {
  BanListEntry,
  BatchBanItem,
  BatchBanJob,
  BatchPlanProgress,
  BawuLogItem,
  BawuStatsResponse,
  BlacklistSyncExecuteRequest,
  BlacklistSyncExecuteResult,
  BlacklistSyncPreviewRequest,
  BlacklistSyncPreviewResponse,
  BlockRequest,
  BlockResult,
  CreateLoopBanRequest,
  DeleteContentRequest,
  ForumBlacklistEntry,
  ForumBlacklistModifyRequest,
  LoopBanTask,
  ModerationRemindersSummary,
  PurgeUserExecuteRequest,
  PurgeUserPreviewRequest,
  PurgeUserPreviewResponse,
  RecycleBinItem,
  RecycleBinRecoverRequest,
  RecycleBinRecoverResponse,
  ReviewQueueItem,
  UnblockAppeal,
  UnblockRequest,
} from '../types';
import {
  del,
  downloadText,
  get,
  getOptional,
  getPage,
  MODEL_TIMEOUT,
  patch,
  post,
  seg,
  type Ok,
} from './http';

export interface CircuitBreakerState {
  tripped: boolean;
  count: number;
  window_secs: number;
  threshold: number;
}

export interface PatrolRunRecord {
  id: string;
  fid: number;
  forum_name: string;
  started_at: string;
  scanned_threads: number;
  scanned_replies: number;
  scanned_images: number;
  cache_hits: number;
  llm_calls: number;
  queued_reviews: number;
  auto_executed: number;
  radar_alerts: number;
  duration_ms: number;
  status: string;
}

export interface PatrolStatus {
  paused: boolean;
  active_patrol_forums?: number;
  circuit_breakers: Record<string, CircuitBreakerState>;
  recent_runs: PatrolRunRecord[];
}

export interface KeywordIdentifyItem {
  thread_id: number;
  post_id: number;
  sub_post_id: number;
  /** 1 = 主题帖, 2 = 回复楼层, 3 = 楼中楼 */
  item_type: number;
  title: string;
  content: string;
  author_name: string;
  author_portrait: string;
  create_time: string;
  keywords: string[];
  deal_status: number;
  deal_type: number;
  operator_name: string;
  raw_deal_info: string;
}

export interface KeywordIdentifyPage {
  items: KeywordIdentifyItem[];
  has_more: boolean;
  total: number;
  page: number;
  tbs: string | null;
}

export interface KeywordAutoConfig {
  keywords_list: string[];
  low_keywords_list: string[];
}

export interface CommitKeywordItemInput {
  item_type: number;
  thread_id: number;
  post_id: number;
  sub_post_id: number;
  keywords: string[];
}

export interface CommitKeywordResultsRequest {
  deal_type: 1 | 2 | 3;
  call_from?: 1 | 2;
  items: CommitKeywordItemInput[];
  del_reason?: string;
}

export interface CommitKeywordResultsResponse {
  ok: boolean;
  count: number;
  deal_type: number;
}

export type ReviewDecision = 'approve_delete' | 'approve_block' | 'dismiss' | 'dismiss_add_lore';

export const moderationApi = {
  // 吧务处置、批量与循环封禁
  block: (body: BlockRequest) => post<BlockResult[]>('/api/moderation/block', body, 120_000),
  unblock: (body: UnblockRequest) => post<Ok>('/api/moderation/unblock', body),
  /** blocked 只在要求同时封禁时有意义：内容删掉了，但封禁可能没成功 */
  deleteContent: (body: DeleteContentRequest) =>
    post<{ ok: true; blocked?: boolean; block_error?: string | null }>('/api/moderation/delete', body, 60_000),
  recoverContent: (body: { account_id?: string | null; fid: number; tid: number; pid?: number | null }) =>
    post<Ok>('/api/moderation/recover', body),
  blocks: (fid: number, page: number) => getPage<BanListEntry>(`/api/forums/${fid}/blocks`, { page }),
  appeals: (fid: number, page: number) => getPage<UnblockAppeal>(`/api/forums/${fid}/appeals`, { page }),
  handleAppeals: (fid: number, appealIds: number[], refuse: boolean) =>
    post<Ok>(`/api/forums/${fid}/appeals/handle`, { appeal_ids: appealIds, refuse }),
  listKeywordResults: (
    fid: number,
    params?: {
      page?: number;
      rn?: number;
      item_type?: number;
      keyword?: string;
      history?: boolean;
      time_days?: number;
    },
  ) =>
    get<KeywordIdentifyPage>(`/api/forums/${fid}/keyword-results`, {
      page: params?.page ?? 1,
      rn: params?.rn ?? 20,
      item_type: params?.item_type ?? 0,
      keyword: params?.keyword?.trim() ?? '',
      history: params?.history ? true : false,
      ...(params?.history && params?.time_days ? { time_days: params.time_days } : {}),
    }),
  getKeywordAutoConfig: (fid: number) =>
    get<KeywordAutoConfig>(`/api/forums/${fid}/keyword-config`),
  commitKeywordResults: (fid: number, body: CommitKeywordResultsRequest) =>
    post<CommitKeywordResultsResponse>(`/api/forums/${fid}/keyword-results/commit`, body, 60_000),
  bawuLogs: (fid: number, kind: 'post' | 'user', page: number) =>
    getPage<BawuLogItem>(`/api/forums/${fid}/bawu-logs`, { kind, page }),
  batchJobs: () => get<BatchBanJob[]>('/api/batch-jobs'),
  parseBatch: (rawText: string, fid: number) =>
    post<BatchBanItem[]>('/api/batch-jobs/parse', { raw_text: rawText, fid }, 120_000),
  createBatch: (body: {
    account_id?: string | null;
    fid: number;
    day: number;
    reason: string;
    items: BatchBanItem[];
  }) => post<BatchBanJob>('/api/batch-jobs', body),
  retryBatch: (id: string) => post<BatchBanJob>(`/api/batch-jobs/${seg(id)}/retry-failed`),
  loopBans: () => get<LoopBanTask[]>('/api/loop-bans'),
  createLoopBan: (body: CreateLoopBanRequest) => post<LoopBanTask>('/api/loop-bans', body),
  updateLoopBan: (
    id: string,
    body: Partial<Pick<LoopBanTask, 'status' | 'day' | 'interval_hours' | 'reason' | 'total_rounds'>>,
  ) => patch<LoopBanTask>(`/api/loop-bans/${seg(id)}`, body),
  runLoopBan: (id: string) => post<LoopBanTask>(`/api/loop-bans/${seg(id)}/run-now`),
  deleteLoopBan: (id: string) => del(`/api/loop-bans/${seg(id)}`),

  // 巡检与待审
  patrolStatus: () => getOptional<PatrolStatus>('/api/patrol/status'),
  setPatrolPaused: (paused: boolean) => post<{ paused: boolean }>('/api/patrol/pause', { paused }),
  resetCircuitBreaker: (fid: number) => post<Ok>(`/api/patrol/circuit-breaker/${fid}/reset`),
  triggerPatrol: async (fid: number): Promise<{ scanned: number; added: number }> => {
    const r = await post<Partial<Record<'scanned_threads' | 'scanned' | 'new_reviews' | 'review_added', number>>>(
      `/api/patrol/trigger/${fid}`,
      {},
      MODEL_TIMEOUT,
    );
    return { scanned: r.scanned_threads ?? r.scanned ?? 0, added: r.new_reviews ?? r.review_added ?? 0 };
  },
  reviews: (status: string, fid?: number | null) => get<ReviewQueueItem[]>('/api/reviews', { status, fid }),
  decideReview: (
    id: string,
    body: { decision: ReviewDecision; block_days?: number; reason?: string },
  ) => post<ReviewQueueItem>(`/api/reviews/${seg(id)}/decide`, body),

  // 官方吧务待办聚合（服务端严格校验证实管辖吧）
  moderation: {
    reminders: (opts?: { refresh?: boolean }) =>
      get<ModerationRemindersSummary>(
        '/api/moderation/reminders',
        opts?.refresh ? { refresh: true } : undefined,
      ),
  },

  // 大吧主与吧务闭环
  setThreadGood: (fid: number, tid: number, cancel: boolean) =>
    post<{ ok: boolean; fid: number; tid: number; cancel: boolean }>(
      `/api/forums/${fid}/threads/${tid}/good`,
      { cancel },
    ),
  setThreadTop: (fid: number, tid: number, cancel: boolean) =>
    post<{ ok: boolean; fid: number; tid: number; cancel: boolean }>(
      `/api/forums/${fid}/threads/${tid}/top`,
      { cancel },
    ),
  recycleBin: (fid: number, page = 1) =>
    getPage<RecycleBinItem>(`/api/forums/${fid}/recycle-bin`, { page }),
  recoverRecycleBin: (fid: number, body: RecycleBinRecoverRequest) =>
    post<RecycleBinRecoverResponse>(`/api/forums/${fid}/recycle-bin/recover`, body, 120_000),
  previewPurgeUser: (fid: number, body: PurgeUserPreviewRequest) =>
    post<PurgeUserPreviewResponse>(`/api/forums/${fid}/purge-user/preview`, body, 60_000),
  executePurgeUser: (fid: number, body: PurgeUserExecuteRequest) =>
    post<BatchPlanProgress>(`/api/forums/${fid}/purge-user/execute`, body, 180_000),
  forumBlacklist: (fid: number, page = 1) =>
    getPage<ForumBlacklistEntry>(`/api/forums/${fid}/blacklist`, { page }),
  addForumBlacklist: (fid: number, body: ForumBlacklistModifyRequest) =>
    post<{ ok: boolean; fid: number; portrait: string; user_id: number }>(
      `/api/forums/${fid}/blacklist`,
      body,
    ),
  removeForumBlacklist: (fid: number, body: ForumBlacklistModifyRequest) =>
    del(`/api/forums/${fid}/blacklist`, body),
  previewBlacklistSync: (body: BlacklistSyncPreviewRequest) =>
    post<BlacklistSyncPreviewResponse>('/api/blacklist/sync/preview', body, 120_000),
  executeBlacklistSync: (body: BlacklistSyncExecuteRequest) =>
    post<BlacklistSyncExecuteResult[]>('/api/blacklist/sync/execute', body, 180_000),
  bawuStats: (fid: number, pages = 2) =>
    get<BawuStatsResponse>(`/api/forums/${fid}/bawu-stats`, { pages }),
  exportBawuStats: (fid: number, format: 'csv' | 'json', pages = 3) =>
    downloadText(`/api/forums/${fid}/bawu-stats/export`, { format, pages }),
};
