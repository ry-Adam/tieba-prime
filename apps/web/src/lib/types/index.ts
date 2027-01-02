/**
 * 共享领域类型的「传输形态」。
 *
 * 生成的类型把服务端 i64 标成 bigint，但 JSON 解析出来实际是 number（贴吧各类编号都在安全整数内）。
 * 这里只做机械映射，不手写任何字段；字段真相仍在 ./generated。
 */
import type * as G from './generated';
import type { ForumAppealReminder as RawForumAppealReminder } from './generated/ForumAppealReminder';
import type { ModerationRemindersSummary as RawModerationRemindersSummary } from './generated/ModerationRemindersSummary';
import type { PrivateMessageContact as RawPrivateMessageContact } from './generated/PrivateMessageContact';
import type { PrivateMessageContactsResponse as RawPrivateMessageContactsResponse } from './generated/PrivateMessageContactsResponse';
import type { PrivateMessageHistoryResponse as RawPrivateMessageHistoryResponse } from './generated/PrivateMessageHistoryResponse';
import type { PrivateMessageItem as RawPrivateMessageItem } from './generated/PrivateMessageItem';
import type { PrivateMessageKind as RawPrivateMessageKind } from './generated/PrivateMessageKind';
import type { PrivateMessageMedia as RawPrivateMessageMedia } from './generated/PrivateMessageMedia';
import type { JsonValue } from './generated/serde_json/JsonValue';

export type { JsonValue };

export type Wire<T> = T extends bigint
  ? number
  : T extends string | number | boolean | null | undefined
    ? T
    : T extends JsonValue
      ? T
      : T extends Array<infer U>
        ? Array<Wire<U>>
        : T extends object
          ? { [K in keyof T]: Wire<T[K]> }
          : T;

export type {
  AccountHealth,
  AccountRole,
  ActionConfirmCard,
  AiVerdict,
  AssistantChatMessage,
  AssistantChatRequest,
  AssistantMemoryCategory,
  AssistantMemoryItem,
  AssistantPermissionDomain,
  AssistantPermissions,
  AssistantReplyLength,
  AssistantSessionSummary,
  AssistantToolStep,
  AssistantUserProfile,
  AuditEvent,
  BatchBanItem,
  BatchJobStatus,
  BawuRole,
  ContentBadge,
  CreateAccountRequest,
  CreateAssistantMemoryRequest,
  DeepLinkCard,
  DisplayMode,
  FootprintSource,
  InspectTraceHit,
  KnowledgePackCategory,
  KnowledgePackSummary,
  LoopBanStatus,
  LoreScope,
  LoreSecondaryLogic,
  MatchedSlangNote,
  MediaItem,
  ModCheckStatus,
  ModelProtocol,
  NotificationChannel,
  NotificationChannelType,
  NotificationEventType,
  PermissionPolicy,
  PromptBlockPreview,
  PromptStep,
  QrLoginStatus,
  QuickCondition,
  ReviewItemStatus,
  RuleActionConfig,
  RuleScope,
  SystemHealth,
  TemplateAudience,
  TextCleaner,
  TextCleanerStage,
  UserLocalNote,
  UserPrivacySummary,
} from './generated';

export type Account = Wire<G.Account>;
export type AssistantConfig = Omit<
  Wire<G.AssistantConfig>,
  'default_character_id' | 'thinking_display_policy' | 'reply_length'
> & {
  default_character_id?: string | null;
  thinking_display_policy?: string | null;
  reply_length?: G.AssistantReplyLength;
};
export type AuthorBrief = Wire<G.AuthorBrief>;
export type BanListEntry = Wire<G.BanListEntry>;
export type BatchBanJob = Wire<G.BatchBanJob>;
export type BawuLogItem = Wire<G.BawuLogItem>;
export type BlockRequest = Wire<G.BlockRequest>;
export type BlockResult = Wire<G.BlockResult>;
export type CacheStatsView = Wire<G.CacheStatsView>;
export type CommentItem = Wire<G.CommentItem>;
export type ContentSnapshot = Wire<G.ContentSnapshot>;
export type CreateLoopBanRequest = Wire<G.CreateLoopBanRequest>;
export type CreateModelProviderRequest = Wire<G.CreateModelProviderRequest>;
export type DailyActivityBucket = Wire<G.DailyActivityBucket>;
export type DeleteContentRequest = Wire<G.DeleteContentRequest>;
export type Forum = Wire<G.Forum>;
export type ForumAppealReminder = Wire<RawForumAppealReminder>;
export type HourlyActivityBucket = Wire<G.HourlyActivityBucket>;
export type InspectItemRequest = Wire<G.InspectItemRequest>;
export type InspectItemResponse = Wire<G.InspectItemResponse>;
export type KeywordFrequency = Wire<G.KeywordFrequency>;
export type LoopBanTask = Wire<G.LoopBanTask>;
export type MessageUnreadSummary = Wire<G.MessageUnreadSummary>;
export type ModelProvider = Wire<G.ModelProvider>;
export type ModelRoleRouting = Wire<G.ModelRoleRouting>;
export type ModerationRemindersSummary = Wire<RawModerationRemindersSummary>;
export type NotificationRoute = Wire<G.NotificationRoute>;
export type PostItem = Wire<G.PostItem>;
export type PrivateMessageContact = Wire<RawPrivateMessageContact>;
export type PrivateMessageContactsResponse = Wire<RawPrivateMessageContactsResponse>;
export type PrivateMessageHistoryResponse = Wire<RawPrivateMessageHistoryResponse>;
export type PrivateMessageItem = Wire<RawPrivateMessageItem>;
export type PrivateMessageKind = RawPrivateMessageKind;
export type PrivateMessageMedia = Wire<RawPrivateMessageMedia>;
export type ProbeUserForumsRequest = Wire<G.ProbeUserForumsRequest>;
export type ProbeUserForumsResponse = Wire<G.ProbeUserForumsResponse>;
export type QrLoginSession = Wire<G.QrLoginSession>;
export type ReviewQueueItem = Wire<G.ReviewQueueItem>;
export type RulePreset = Wire<G.RulePreset>;
export type RuleTestRequest = Wire<G.RuleTestRequest>;
export type RuleTestResult = Wire<G.RuleTestResult>;
export type ThreadDetail = Wire<G.ThreadDetail>;
export type ThreadSummary = Wire<G.ThreadSummary>;
export type UnblockAppeal = Wire<G.UnblockAppeal>;
export type UnblockRequest = Wire<G.UnblockRequest>;
export type UserCard = Wire<G.UserCard>;
export type UserDossier = Wire<G.UserDossier>;
export type UserForumFootprint = Wire<G.UserForumFootprint>;
export type UserForumStatus = Wire<G.UserForumStatus>;
export type UserSearchItem = Wire<G.UserSearchItem>;
export type UserSearchResponse = Wire<G.UserSearchResponse>;
export type ReplayForumRequest = Wire<G.ReplayForumRequest>;
export type ReplayForumResponse = Wire<G.ReplayForumResponse>;
export type ReplayItemResult = Wire<G.ReplayItemResult>;
export type RuleScenarioTemplate = Wire<G.RuleScenarioTemplate>;
export type TiebaMessageItem = Wire<G.TiebaMessageItem>;
export type TiebaMessagePage = Wire<G.TiebaMessagePage>;
export type WsEvent = Wire<G.WsEvent>;

// Round 7 共享领域类型（全部机械映射自 ./generated，零重复定义）
export type {
  QuickMuteKind,
  SignForumStatus,
  ThreadExportFormat,
  ThreadSearchSort,
} from './generated';
export type BatchPlanProgress = Wire<G.BatchPlanProgress>;
export type BatchPlanTarget = Wire<G.BatchPlanTarget>;
export type BawuOperatorStat = Wire<G.BawuOperatorStat>;
export type BawuStatsResponse = Wire<G.BawuStatsResponse>;
export type BlacklistSyncExecuteRequest = Wire<G.BlacklistSyncExecuteRequest>;
export type BlacklistSyncExecuteResult = Wire<G.BlacklistSyncExecuteResult>;
export type BlacklistSyncPreviewRequest = Wire<G.BlacklistSyncPreviewRequest>;
export type BlacklistSyncPreviewResponse = Wire<G.BlacklistSyncPreviewResponse>;
export type BlacklistSyncTargetDiff = Wire<G.BlacklistSyncTargetDiff>;
export type BookmarkItem = Wire<G.BookmarkItem>;
export type ForumBlacklistEntry = Wire<G.ForumBlacklistEntry>;
export type ForumBlacklistModifyRequest = Wire<G.ForumBlacklistModifyRequest>;
export type ForumSyncProgressEvent = Wire<G.ForumSyncProgressEvent>;
export type PurgeUserExecuteRequest = Wire<G.PurgeUserExecuteRequest>;
export type PurgeUserPreviewRequest = Wire<G.PurgeUserPreviewRequest>;
export type PurgeUserPreviewResponse = Wire<G.PurgeUserPreviewResponse>;
export type QuickMuteRequest = Wire<G.QuickMuteRequest>;
export type QuickMuteResult = Wire<G.QuickMuteResult>;
export type ReadHistoryItem = Wire<G.ReadHistoryItem>;
export type RecycleBinItem = Wire<G.RecycleBinItem>;
export type RecycleBinRecoverItem = Wire<G.RecycleBinRecoverItem>;
export type RecycleBinRecoverItemResult = Wire<G.RecycleBinRecoverItemResult>;
export type RecycleBinRecoverRequest = Wire<G.RecycleBinRecoverRequest>;
export type RecycleBinRecoverResponse = Wire<G.RecycleBinRecoverResponse>;
export type SelfPostsDeleteRequest = Wire<G.SelfPostsDeleteRequest>;
export type SelfPostsScanRequest = Wire<G.SelfPostsScanRequest>;
export type SelfPostsScanResponse = Wire<G.SelfPostsScanResponse>;
export type SignAccountStatus = Wire<G.SignAccountStatus>;
export type SignAllRequest = Wire<G.SignAllRequest>;
export type SignConfig = Wire<G.SignConfig>;
export type SignForumRequest = Wire<G.SignForumRequest>;
export type SignLogEntry = Wire<G.SignLogEntry>;
export type SignProgressEvent = Wire<G.SignProgressEvent>;
export type SignRunResult = Wire<G.SignRunResult>;
export type ThreadExportRequest = Wire<G.ThreadExportRequest>;
export type ThreadExportResult = Wire<G.ThreadExportResult>;
export type ThreadModFlagRequest = Wire<G.ThreadModFlagRequest>;
export type ThreadSearchResponse = Wire<G.ThreadSearchResponse>;
export type ThreadSearchResultItem = Wire<G.ThreadSearchResultItem>;
export type UnfollowExecuteRequest = Wire<G.UnfollowExecuteRequest>;
export type UnfollowPreviewItem = Wire<G.UnfollowPreviewItem>;
export type UnfollowPreviewRequest = Wire<G.UnfollowPreviewRequest>;
export type UnfollowPreviewResponse = Wire<G.UnfollowPreviewResponse>;
export type UpdateAssistantMemoryRequest = Wire<G.UpdateAssistantMemoryRequest>;
export type UpdateAssistantSessionRequest = Wire<G.UpdateAssistantSessionRequest>;
export type UpdateAssistantUserProfileRequest = Wire<G.UpdateAssistantUserProfileRequest>;
export type UpdateBookmarkRequest = Wire<G.UpdateBookmarkRequest>;
export type UpdateSignConfigRequest = Wire<G.UpdateSignConfigRequest>;
export type UpsertBookmarkRequest = Wire<G.UpsertBookmarkRequest>;

// Round 8 共享领域类型（全部机械映射自 ./generated，零重复定义）
export type { DraftReplyStyle, ThreadBumpStatus } from './generated';
export type ArchivedThreadSummary = Wire<G.ArchivedThreadSummary>;
export type ArchiveSyncRequest = Wire<G.ArchiveSyncRequest>;
export type ArchiveSyncResult = Wire<G.ArchiveSyncResult>;
export type CreateThreadBumpRequest = Wire<G.CreateThreadBumpRequest>;
export type DeleteThreadBumpResult = Wire<G.DeleteThreadBumpResult>;
export type DraftReplyRequest = Wire<G.DraftReplyRequest>;
export type DraftReplyResponse = Wire<G.DraftReplyResponse>;
export type OfflineThreadDetail = Wire<G.OfflineThreadDetail>;
export type PatchThreadBumpRequest = Wire<G.PatchThreadBumpRequest>;
export type ThreadBumpLogEntry = Wire<G.ThreadBumpLogEntry>;
export type ThreadBumpTask = Wire<G.ThreadBumpTask>;
export type ThreadImagesExportRequest = Wire<G.ThreadImagesExportRequest>;

// Wave 1.5E-2A 模型配置与目录类型（全部机械映射自 ./generated）
export type { ThinkingEffort } from './generated';
export type DiscoveredModel = Wire<G.DiscoveredModel>;
export type ModelListResponse = Wire<G.ModelListResponse>;
export type ModelTestResult = Wire<G.ModelTestResult>;
export type VendorPreset = Wire<G.VendorPreset>;
export type ModelCapabilityRule = Wire<G.ModelCapabilityRule>;
export type ProviderCatalog = Wire<G.ProviderCatalog>;
export type CatalogRefreshRequest = Wire<G.CatalogRefreshRequest>;
export type CatalogRefreshResult = Wire<G.CatalogRefreshResult>;

// Round 9 共享领域类型（全部机械映射自 ./generated，零重复定义）
export type { AnalysisHintLevel, HistoryAnalysisLayer } from './generated';
export type AnalysisDimension = Wire<G.AnalysisDimension>;
export type AnalysisExemption = Wire<G.AnalysisExemption>;
export type AnalysisForumRule = Wire<G.AnalysisForumRule>;
export type DimensionScoreItem = Wire<G.DimensionScoreItem>;
export type DraftProfilePreview = Wire<G.DraftProfilePreview>;
export type ForumAnalysisProfile = Wire<G.ForumAnalysisProfile>;
export type ForumNavTab = Wire<G.ForumNavTab> & { is_general_tab?: boolean };
export interface ForumGoodClassify {
  class_id: number;
  class_name: string;
}
export interface ForumUserLevel {
  level_id: number;
  level_name: string;
  cur_score: number;
  levelup_score: number;
}
export interface ForumFeedMeta {
  nav_tabs?: ForumNavTab[];
  good_classifies?: ForumGoodClassify[];
  member_num?: number | null;
  post_num?: number | null;
  thread_num?: number | null;
  slogan?: string | null;
  avatar_url?: string | null;
  user_level?: ForumUserLevel | null;
}
export interface ForumThreadsResponse {
  items: ThreadSummary[];
  has_more: boolean;
  next_page?: number;
  fid?: number | null;
  fname?: string | null;
  meta?: ForumFeedMeta | null;
}
export type ForumSearchPage = Wire<G.ForumSearchPage>;
export type ForumSearchPostItem = Wire<G.ForumSearchPostItem>;
export type HistoryAnalysisEvidence = Wire<G.HistoryAnalysisEvidence>;
export type HistoryAnalysisResult = Wire<G.HistoryAnalysisResult>;
export type OfficialBookmarkItem = Wire<G.OfficialBookmarkItem>;
export type OfficialBookmarkPage = Wire<G.OfficialBookmarkPage>;
export type PersonalizedFeedItem = Wire<G.PersonalizedFeedItem>;
export type PersonalizedFeedPage = Wire<G.PersonalizedFeedPage>;
export type AgreeRequest = Wire<G.AgreeRequest>;
export type AgreeResult = Wire<G.AgreeResult>;
export type ReplyThreadRequest = Wire<G.ReplyThreadRequest>;
export type ReplyThreadResult = Wire<G.ReplyThreadResult>;
export type ForumFollowRequest = Wire<G.ForumFollowRequest>;
export type ForumFollowResult = Wire<G.ForumFollowResult>;
export type ForumSearchItem = Wire<G.ForumSearchItem>;
export type ForumSearchResponse = Wire<G.ForumSearchResponse>;
export type VideoMedia = Wire<G.VideoMedia>;
export type SendPrivateMessageRequest = Wire<G.SendPrivateMessageRequest>;
export type SendPrivateMessageResponse = Wire<G.SendPrivateMessageResponse>;
export type SignForumItem = Wire<G.SignForumItem>;
export type SignForumListSnapshot = Wire<G.SignForumListSnapshot>;
export type TiebaAgreeItem = Wire<G.TiebaAgreeItem>;
export type TiebaAgreePage = Wire<G.TiebaAgreePage>;
export type UserModForumStatus = Wire<G.UserModForumStatus>;
export type UserModStatusResponse = Wire<G.UserModStatusResponse>;
export type UserPostsPage = Wire<G.UserPostsPage>;
export type HotTopicItem = Wire<G.HotTopicItem>;
export type HotTopicDetail = Wire<G.HotTopicDetail>;
export type OfficialNoticeItem = Wire<G.OfficialNoticeItem>;
export type OfficialNoticesPage = Wire<G.OfficialNoticesPage>;
export type LoreEntry = Wire<G.LoreEntry>;
export type KnowledgePacksResponse = Wire<G.KnowledgePacksResponse>;
export type ToggleKnowledgePackRequest = Wire<G.ToggleKnowledgePackRequest>;
export type TeachKnowledgeRequest = Wire<G.TeachKnowledgeRequest>;
export type TeachKnowledgeResponse = Wire<G.TeachKnowledgeResponse>;

// Wave 10I 远端知识包与场景指南热同步类型
export type RemoteLoreEntrySpec = Wire<G.RemoteLoreEntrySpec>;
export type RemoteKnowledgePackSpec = Wire<G.RemoteKnowledgePackSpec>;
export type RemotePlaybookSpec = Wire<G.RemotePlaybookSpec>;
export type RemoteKnowledgeBundle = Wire<G.RemoteKnowledgeBundle>;
export type KnowledgeSyncConfig = Wire<G.KnowledgeSyncConfig>;
export type KnowledgeSyncStatus = Wire<G.KnowledgeSyncStatus>;
export type UpdateKnowledgeSyncConfigRequest = Wire<G.UpdateKnowledgeSyncConfigRequest>;
export type TriggerKnowledgeSyncRequest = Wire<G.TriggerKnowledgeSyncRequest>;
