import type {
  Account,
  AccountRole,
  ArchivedThreadSummary,
  ArchiveSyncRequest,
  ArchiveSyncResult,
  AuditEvent,
  BatchPlanProgress,
  CacheStatsView,
  CreateAccountRequest,
  CreateThreadBumpRequest,
  DeleteThreadBumpResult,
  Forum,
  NotificationChannel,
  NotificationRoute,
  OfflineThreadDetail,
  PatchThreadBumpRequest,
  QrLoginSession,
  SelfPostsDeleteRequest,
  SelfPostsScanRequest,
  SelfPostsScanResponse,
  SignAccountStatus,
  SignAllRequest,
  SignConfig,
  SignForumListSnapshot,
  SignForumRequest,
  SignLogEntry,
  SignRunResult,
  SystemHealth,
  ThreadBumpLogEntry,
  ThreadBumpStatus,
  ThreadBumpTask,
  ThreadExportRequest,
  ThreadExportResult,
  ThreadImagesExportRequest,
  ThreadSearchResponse,
  UnfollowExecuteRequest,
  UnfollowPreviewRequest,
  UnfollowPreviewResponse,
  UpdateSignConfigRequest,
} from '../types';
import type { UpdateCheckResult, UpdatePreferences } from '../utils/update';
import {
  del,
  get,
  getOptional,
  patch,
  post,
  postDownloadZip,
  put,
  request,
  seg,
  type Ok,
} from './http';

export type CacheStats = CacheStatsView;

export interface NotificationDelivery {
  id: string;
  channel_id: string;
  channel_name: string;
  title: string;
  body?: string | null;
  link?: string | null;
  url?: string | null;
  status: string;
  error?: string | null;
  attempts: number;
  created_at: string;
}

export const systemApi = {
  // 系统与鉴权
  health: (target?: { baseUrl: string; token: string | null }) =>
    request<SystemHealth>('GET', '/api/health', { target, timeoutMs: 8000 }),
  cacheStats: () => getOptional<CacheStats>('/api/system/cache-stats'),
  login: (password: string, baseUrl: string) =>
    request<{ token: string }>('POST', '/api/auth/login', {
      body: { password },
      target: { baseUrl, token: null },
    }),
  wsTicket: () => request<{ ticket: string; ttl_secs?: number }>('POST', '/api/auth/ws-ticket'),
  auth: {
    wsTicket: () => request<{ ticket: string; ttl_secs?: number }>('POST', '/api/auth/ws-ticket'),
  },

  // 多账号与登录
  accounts: () => get<Account[]>('/api/accounts'),
  createAccount: (body: CreateAccountRequest) => post<Account>('/api/accounts', body),
  updateAccount: (id: string, body: { label?: string; role?: AccountRole; is_default?: boolean }) =>
    patch<Account>(`/api/accounts/${seg(id)}`, body),
  deleteAccount: (id: string) => del(`/api/accounts/${seg(id)}`),
  checkAccount: (id: string) => post<Account>(`/api/accounts/${seg(id)}/check`),
  syncForums: (id: string) => post<Forum[]>(`/api/accounts/${seg(id)}/sync-forums`),
  startQrLogin: () => post<QrLoginSession>('/api/accounts/qr/start'),
  // 服务端会守着扫码结果最长约 40 秒，要比它等得更久
  pollQrLogin: (sign: string) => get<QrLoginSession>('/api/accounts/qr/poll', { sign }, 60_000),
  accountFromBrowser: (body: { label?: string; role: AccountRole; bduss: string; stoken?: string }) =>
    post<Account>('/api/accounts/from-browser', body),

  // 操作记录与提醒
  auditLogs: (limit = 100) => get<AuditEvent[]>('/api/audit-logs', { limit }),
  channels: () => get<NotificationChannel[]>('/api/notifications/channels'),
  saveChannel: (body: NotificationChannel) => post<NotificationChannel>('/api/notifications/channels', body),
  deleteChannel: (id: string) => del(`/api/notifications/channels/${seg(id)}`),
  testChannel: (id: string) =>
    post<{ ok: boolean; message: string }>(`/api/notifications/channels/${seg(id)}/test`),
  routes: () => get<NotificationRoute[]>('/api/notifications/routes'),
  saveRoute: (body: NotificationRoute) => post<NotificationRoute>('/api/notifications/routes', body),
  deleteRoute: (id: string) => del(`/api/notifications/routes/${seg(id)}`),
  notificationDeliveries: async (limit = 30): Promise<{ items: NotificationDelivery[] }> => {
    const r = await getOptional<{ items?: NotificationDelivery[] } | NotificationDelivery[]>(
      '/api/notifications/deliveries',
      { limit },
    );
    if (!r) return { items: [] };
    return { items: Array.isArray(r) ? r : (r.items ?? []) };
  },
  retryNotificationDelivery: (id: string) =>
    post<NotificationDelivery | Ok>(`/api/notifications/deliveries/${seg(id)}/retry`),

  // 签到引擎
  sign: {
    status: (query?: { account_id?: string; date?: string }) =>
      get<SignAccountStatus[]>('/api/sign/status', query),
    forum: (body: SignForumRequest) => post<SignLogEntry>('/api/sign/forum', body),
    all: (body?: SignAllRequest) => post<SignRunResult[]>('/api/sign/all', body ?? {}, 180_000),
    getConfig: (accountId: string) => get<SignConfig>(`/api/sign/config/${seg(accountId)}`),
    updateConfig: (accountId: string, body: UpdateSignConfigRequest) =>
      put<SignConfig>(`/api/sign/config/${seg(accountId)}`, body),
    logs: (query?: { account_id?: string; date?: string; limit?: number }) =>
      get<SignLogEntry[]>('/api/sign/logs', query),
    catchUp: () => post<SignRunResult[]>('/api/sign/catch-up', {}, 180_000),
  },
  getSignForums: (refresh = false) =>
    get<SignForumListSnapshot>('/api/sign/forums', refresh ? { refresh: true } : undefined),

  // 账号自主整理（批量取关 / 清理本人历史发言）
  previewUnfollow: (accountId: string, body?: UnfollowPreviewRequest) =>
    post<UnfollowPreviewResponse>(`/api/accounts/${seg(accountId)}/unfollow/preview`, body ?? {}, 60_000),
  executeUnfollow: (accountId: string, body: UnfollowExecuteRequest) =>
    post<BatchPlanProgress>(`/api/accounts/${seg(accountId)}/unfollow/execute`, body, 180_000),
  scanSelfPosts: (accountId: string, body?: SelfPostsScanRequest) =>
    post<SelfPostsScanResponse>(`/api/accounts/${seg(accountId)}/self-posts/scan`, body ?? {}, 60_000),
  deleteSelfPosts: (accountId: string, body: SelfPostsDeleteRequest) =>
    post<BatchPlanProgress>(`/api/accounts/${seg(accountId)}/self-posts/delete`, body, 180_000),

  // 合规定时维护、整帖导出、离线存档增量同步、本地全文检索、图片打包
  exportThread: (tid: number, body: ThreadExportRequest) =>
    post<ThreadExportResult>(`/api/threads/${tid}/export`, body, 180_000),
  listThreadBumps: (query?: { fid?: number; tid?: number; status?: ThreadBumpStatus }) =>
    get<ThreadBumpTask[]>('/api/thread-bumps', query),
  createThreadBump: (body: CreateThreadBumpRequest) =>
    post<ThreadBumpTask>('/api/thread-bumps', body),
  patchThreadBump: (id: string, body: PatchThreadBumpRequest) =>
    patch<ThreadBumpTask>(`/api/thread-bumps/${seg(id)}`, body),
  deleteThreadBump: (id: string) =>
    request<DeleteThreadBumpResult>('DELETE', `/api/thread-bumps/${seg(id)}`),
  runThreadBumpNow: (id: string) =>
    post<ThreadBumpLogEntry>(`/api/thread-bumps/${seg(id)}/run-now`, {}, 60_000),
  listThreadBumpLogs: (id: string, query?: { limit?: number }) =>
    get<ThreadBumpLogEntry[]>(`/api/thread-bumps/${seg(id)}/logs`, query),
  listArchivedThreads: (query?: { fid?: number; q?: string; limit?: number }) =>
    get<ArchivedThreadSummary[]>('/api/archives/threads', query),
  getArchivedThread: (tid: number, query?: { page?: number; lz_only?: boolean }) =>
    get<OfflineThreadDetail>(`/api/archives/threads/${seg(String(tid))}`, query),
  syncArchivedThread: (tid: number, body: ArchiveSyncRequest) =>
    post<ArchiveSyncResult>(`/api/archives/threads/${seg(String(tid))}/sync`, body, 180_000),
  searchArchivedThreads: (query: { q: string; fid?: number; limit?: number }) =>
    get<ThreadSearchResponse>('/api/archives/search', query),
  exportThreadImages: (tid: number, body: ThreadImagesExportRequest) =>
    postDownloadZip(
      `/api/threads/${seg(String(tid))}/export-images`,
      body,
      `thread-${tid}-images.zip`,
    ),

  // 更新检查与偏好
  checkUpdate: (opts?: { force?: boolean; platform?: string }) =>
    get<UpdateCheckResult>('/api/system/update/check', {
      force: opts?.force ? 1 : 0,
      platform: opts?.platform ?? 'auto',
    }),
  getUpdatePrefs: () => get<UpdatePreferences>('/api/system/update/prefs'),
  saveUpdatePrefs: (prefs: UpdatePreferences) =>
    put<UpdatePreferences>('/api/system/update/prefs', prefs),
};
