import type {
  DraftProfilePreview,
  ForumAnalysisProfile,
  HistoryAnalysisResult,
  InspectItemRequest,
  InspectItemResponse,
  JsonValue,
  KnowledgePacksResponse,
  KnowledgeSyncStatus,
  LoreEntry,
  ReplayForumRequest,
  ReplayForumResponse,
  RulePreset,
  RuleScenarioTemplate,
  RuleTestRequest,
  RuleTestResult,
  TeachKnowledgeRequest,
  TeachKnowledgeResponse,
  TextCleaner,
  ToggleKnowledgePackRequest,
  TriggerKnowledgeSyncRequest,
  UpdateKnowledgeSyncConfigRequest,
} from '../types';
import { del, get, MODEL_TIMEOUT, post, put, request, seg } from './http';

export interface RuleImportResult {
  imported_presets: number;
  imported_lore: number;
  imported_cleaners: number;
}

export const rulesApi = {
  // 规则、词库、清洗与回放
  presets: () => get<RulePreset[]>('/api/rules/presets'),
  savePreset: (body: RulePreset) => post<RulePreset>('/api/rules/presets', body),
  deletePreset: (id: string) => del(`/api/rules/presets/${seg(id)}`),
  lore: () => get<LoreEntry[]>('/api/rules/lore'),
  saveLore: (body: LoreEntry) => post<LoreEntry>('/api/rules/lore', body),
  createLore: (body: LoreEntry) => post<LoreEntry>('/api/rules/lore', body),
  deleteLore: (id: string) => del(`/api/rules/lore/${seg(id)}`),
  knowledgePacks: (fid?: number) =>
    get<KnowledgePacksResponse>('/api/knowledge/packs', fid && fid > 0 ? { fid } : undefined),
  toggleKnowledgePack: (packId: string, body: ToggleKnowledgePackRequest) =>
    put<KnowledgePacksResponse>(`/api/knowledge/packs/${encodeURIComponent(packId)}/toggle`, body),
  resetKnowledgePack: (packId: string, fid?: number) => {
    const qs = fid && fid > 0 ? `?fid=${fid}` : '';
    return post<KnowledgePacksResponse>(`/api/knowledge/packs/${encodeURIComponent(packId)}/reset` + qs, {});
  },
  teachKnowledge: (body: TeachKnowledgeRequest) =>
    post<TeachKnowledgeResponse>('/api/knowledge/teach', body, MODEL_TIMEOUT),
  knowledgeSyncStatus: () => get<KnowledgeSyncStatus>('/api/knowledge/sync/status'),
  updateKnowledgeSyncConfig: (body: UpdateKnowledgeSyncConfigRequest) =>
    put<KnowledgeSyncStatus>('/api/knowledge/sync/config', body),
  syncKnowledgeNow: (body?: TriggerKnowledgeSyncRequest) =>
    post<KnowledgeSyncStatus>('/api/knowledge/sync/now', body ?? { sync_url: null }, 60_000),
  resetKnowledgeSync: () => post<KnowledgeSyncStatus>('/api/knowledge/sync/reset', {}),
  cleaners: () => get<TextCleaner[]>('/api/rules/cleaners'),
  saveCleaner: (body: TextCleaner) => post<TextCleaner>('/api/rules/cleaners', body),
  deleteCleaner: (id: string) => del(`/api/rules/cleaners/${seg(id)}`),
  testRule: (body: RuleTestRequest) => post<RuleTestResult>('/api/rules/test', body, MODEL_TIMEOUT),
  inspectItem: (body: InspectItemRequest) =>
    post<InspectItemResponse>('/api/rules/inspect-item', body, MODEL_TIMEOUT),
  ruleTemplates: () => get<RuleScenarioTemplate[]>('/api/rules/templates'),
  replayForum: (body: ReplayForumRequest) =>
    post<ReplayForumResponse>('/api/rules/replay-forum', body, MODEL_TIMEOUT),
  exportRules: () => get<JsonValue>('/api/rules/export'),
  importRules: (bundle: JsonValue) => post<RuleImportResult>('/api/rules/import', bundle),

  // 历史智能分析画像
  listAnalysisProfiles: () => get<ForumAnalysisProfile[]>('/api/analysis/profiles'),
  getAnalysisProfile: (fid: number) => get<ForumAnalysisProfile>(`/api/analysis/profiles/${fid}`),
  saveAnalysisProfile: (fid: number, profile: ForumAnalysisProfile) =>
    put<ForumAnalysisProfile>(`/api/analysis/profiles/${fid}`, profile),
  deleteAnalysisProfile: (fid: number) =>
    request<{ deleted: boolean }>('DELETE', `/api/analysis/profiles/${fid}`),
  draftAnalysisProfile: (
    fid: number,
    body: { instruction: string; fname?: string; sample_portraits?: string[] },
  ) => post<DraftProfilePreview>(`/api/analysis/profiles/${fid}/draft`, body, MODEL_TIMEOUT),
  runHistoryAnalysisQuick: (
    portrait: string,
    body: { fid: number; force_refresh?: boolean },
  ) =>
    post<HistoryAnalysisResult>(
      `/api/analysis/users/${encodeURIComponent(portrait)}/quick`,
      body,
    ),
  runHistoryAnalysisDeep: (
    portrait: string,
    body: { fid: number; force_refresh?: boolean },
  ) =>
    post<HistoryAnalysisResult>(
      `/api/analysis/users/${encodeURIComponent(portrait)}/deep`,
      body,
      MODEL_TIMEOUT,
    ),
};
