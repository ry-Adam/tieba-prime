/** docs/API_CONTRACT.md 的完整客户端封装。所有请求都走 request()，错误统一抛 ApiError。 */
import { assistantApi } from './assistant';
import { assistantRpApi } from './assistant-rp';
import { browseApi } from './browse';
import { linksApi } from './links';
import { messagesApi } from './messages';
import { moderationApi } from './moderation';
import { rulesApi } from './rules';
import { systemApi } from './system';

export {
  ApiError,
  cancelPending,
  configureApi,
  errorText,
  eventStreamUrl,
  getApiBaseUrl,
  hasAuthToken,
  mediaStreamUrl,
  setUnauthorizedHandler,
  type ExportThreadImagesResult,
  type ListPage,
} from './http';

export type {
  AssistantChatPayload,
  AssistantImageInputPayload,
  AssistantStreamEvent,
  DiscoverModelsRequest,
} from './assistant';

export type {
  CircuitBreakerState,
  CommitKeywordItemInput,
  CommitKeywordResultsRequest,
  CommitKeywordResultsResponse,
  KeywordAutoConfig,
  KeywordIdentifyItem,
  KeywordIdentifyPage,
  PatrolRunRecord,
  PatrolStatus,
  ReviewDecision,
} from './moderation';

export type { RuleImportResult } from './rules';
export { assistantRpApi } from './assistant-rp';
export type {
  AssistantSessionRpState,
  RpAuthorNote,
  RpCharacterCard,
  RpCharacterImportResult,
  RpChatMessage,
  RpLoreEntry,
  RpLorePackImportResult,
  RpLorePackSummary,
  RpLorePosition,
  RpLoreSecondaryLogic,
  RpOverview,
  RpPreset,
  RpPresetImportResult,
  RpPromptPreview,
  RpPromptPreviewMessage,
  RpPromptStep,
  RpSamplerSettings,
  RpTextCleaner,
  RpTextCleanerStage,
  RpTriggeredLoreItem,
  RpUserPersona,
} from './assistant-rp';

export type { CacheStats, NotificationDelivery } from './system';
export type { ThreadPostSort } from './browse';
export type { ResolvedLinkResponse } from './links';

export const api = {
  ...systemApi,
  ...browseApi,
  ...linksApi,
  ...messagesApi,
  ...moderationApi,
  ...rulesApi,
  ...assistantApi,
  rp: assistantRpApi,
};
