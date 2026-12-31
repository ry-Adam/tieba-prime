import type {
  MessageUnreadSummary,
  OfficialBookmarkPage,
  OfficialNoticesPage,
  PrivateMessageContactsResponse,
  PrivateMessageHistoryResponse,
  ProbeUserForumsRequest,
  ProbeUserForumsResponse,
  SendPrivateMessageRequest,
  SendPrivateMessageResponse,
  TiebaAgreePage,
  TiebaMessagePage,
  UserCard,
  UserDossier,
  UserLocalNote,
  UserModStatusResponse,
  UserPostsPage,
  UserSearchItem,
  UserSearchResponse,
} from '../types';
import { get, getOptional, post, put, seg, type Ok } from './http';

export const messagesApi = {
  // 用户资料、备注与成分档案
  searchUsers: (query: string): Promise<UserSearchResponse> =>
    get<UserSearchResponse>('/api/users/search', { query }),
  resolveUser: (query: string) => get<UserCard>('/api/users/resolve', { query }),
  userCard: (portrait: string) => get<UserCard>(`/api/users/${seg(portrait)}/card`),
  getUserCard: (id: string, opts?: { lite?: boolean }) =>
    get<UserCard>(
      `/api/users/${encodeURIComponent(id)}/card`,
      opts?.lite ? { lite: 1 } : undefined,
    ),
  getUserModStatus: (id: string) =>
    get<UserModStatusResponse>(`/api/users/${encodeURIComponent(id)}/mod-status`),
  getUserPosts: (id: string, page?: number, rn?: number) =>
    get<UserPostsPage>(`/api/users/${encodeURIComponent(id)}/posts`, { page, rn }),
  getUserDossier: (portrait: string): Promise<UserDossier> =>
    get<UserDossier>(`/api/users/${seg(portrait)}/dossier`),
  probeUserForums: (portrait: string, req: ProbeUserForumsRequest): Promise<ProbeUserForumsResponse> =>
    post<ProbeUserForumsResponse>(`/api/users/${seg(portrait)}/probe-forums`, req, 60_000),
  saveNote: (portrait: string, note: UserLocalNote) =>
    put<UserLocalNote>(`/api/users/${seg(portrait)}/note`, note),

  // 关注与粉丝关系
  userFollows: (portraitOrUid: string, page = 1, accountId?: string) =>
    get<{ items: UserSearchItem[]; has_more: boolean }>(`/api/users/${seg(portraitOrUid)}/follows`, {
      page,
      account_id: accountId || undefined,
    }),
  userFans: (portraitOrUid: string, page = 1, accountId?: string) =>
    get<{ items: UserSearchItem[]; has_more: boolean }>(`/api/users/${seg(portraitOrUid)}/fans`, {
      page,
      account_id: accountId || undefined,
    }),
  setUserFollow: (portraitOrUid: string, body: { follow: boolean; account_id?: string }) =>
    post<{ followed: boolean }>(`/api/users/${seg(portraitOrUid)}/follow`, body),

  // 个人主页与官方收藏
  getOfficialBookmarks: (offset?: number, rn?: number) =>
    get<OfficialBookmarkPage>('/api/me/bookmarks', { offset, rn }),
  getMeProfile: (accountId?: string) =>
    getOptional<UserCard>('/api/me/profile', accountId ? { account_id: accountId } : undefined),

  // 账号消息（回复我的 / @我的 / 获赞 / 官方通知 / 新增粉丝 / 未读汇总）
  messageSummary: (opts?: { accountId?: string; forceRefresh?: boolean }) =>
    get<MessageUnreadSummary>('/api/messages/summary', {
      account_id: opts?.accountId,
      force_refresh: opts?.forceRefresh ? true : undefined,
    }),
  messageReplies: (opts?: { accountId?: string; page?: number; forceRefresh?: boolean }) =>
    get<TiebaMessagePage>('/api/messages/replies', {
      account_id: opts?.accountId,
      page: opts?.page,
      force_refresh: opts?.forceRefresh ? true : undefined,
    }),
  messageMentions: (opts?: { accountId?: string; page?: number; forceRefresh?: boolean }) =>
    get<TiebaMessagePage>('/api/messages/mentions', {
      account_id: opts?.accountId,
      page: opts?.page,
      force_refresh: opts?.forceRefresh ? true : undefined,
    }),
  getAgreeMessages: (page?: number) => get<TiebaAgreePage>('/api/messages/agrees', { page }),
  officialNotices: (accountId?: string) =>
    get<OfficialNoticesPage>('/api/messages/official', {
      account_id: accountId || undefined,
    }),
  markOfficialNoticesRead: (body?: { account_id?: string | null; category?: string | null }) =>
    post<{
      ok: true;
      unread_bazhu: number;
      unread_broadcast: number;
      unread_station: number;
      unread_system: number;
    }>('/api/messages/official/read', body ?? {}),
  fanMessages: (opts?: { page?: number; accountId?: string }) =>
    get<{ items: UserSearchItem[]; has_more: boolean }>('/api/messages/fans', {
      page: opts?.page ?? 1,
      account_id: opts?.accountId || undefined,
    }),

  // 私信会话与发送
  privateContacts: (params?: { account_id?: string; offset?: number }) =>
    get<PrivateMessageContactsResponse>('/api/messages/private/contacts', params),
  privateMessages: (
    chatUid: number,
    params?: { account_id?: string; cursor?: number; last_msg_id?: number },
  ) => get<PrivateMessageHistoryResponse>(`/api/messages/private/${chatUid}`, params),
  markPrivateRead: (chatUid: number, accountId?: string) =>
    post<Ok>(`/api/messages/private/${chatUid}/read`, accountId ? { account_id: accountId } : {}),
  sendPrivateMessage: (req: SendPrivateMessageRequest) =>
    post<SendPrivateMessageResponse>('/api/messages/private/send', req),
};
