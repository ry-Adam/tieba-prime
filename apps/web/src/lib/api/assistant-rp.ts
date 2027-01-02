import type {
  AssistantChatMessage,
  AssistantReplyLength,
  JsonValue,
  LoreEntry,
  LoreSecondaryLogic,
  PermissionPolicy,
  PromptStep,
  TextCleaner,
  TextCleanerStage,
} from '../types';
import { streamAssistantSse, type AssistantStreamEvent } from './assistant';
import { readImportFile } from '../components/ai/rp-display';
import { ApiError, del, get, getEndpoint, getSessionSignal, patch, post, postBinary, put, seg, STATUS_TEXT } from './http';

/** 扩展后的提示词步骤（兼容 generated 同步前后的字段形态） */
export type RpPromptStep = PromptStep & {
  marker?: string | null;
  injection_depth?: number | null;
  system_prompt?: boolean;
};

/** 扩展后的世界书插入位置 */
export type RpLorePosition = 'before_char' | 'after_char' | 'an_top' | 'an_bottom' | 'at_depth';

/** 扩展后的世界书次关键词逻辑 */
export type RpLoreSecondaryLogic = LoreSecondaryLogic | 'not_all';

/** 扩展后的世界书词条 */
export type RpLoreEntry = Omit<LoreEntry,
  'secondary_logic' | 'position' | 'depth' | 'case_sensitive' | 'probability' |
  'sticky' | 'cooldown' | 'delay' | 'exclude_recursion' | 'prevent_recursion'
> & {
  secondary_logic: RpLoreSecondaryLogic;
  position?: RpLorePosition;
  depth?: number;
  probability?: number;
  case_sensitive?: boolean;
  whole_word?: boolean;
  order?: number | null;
  sticky?: number;
  cooldown?: number;
  delay?: number;
  exclude_recursion?: boolean;
  prevent_recursion?: boolean;
};

/** 扩展后的正则脚本阶段 */
export type RpTextCleanerStage = TextCleanerStage | 'ai_display' | 'prompt_only' | 'user_input';

/** 扩展后的正则脚本 */
export type RpTextCleaner = Omit<TextCleaner, 'stage'> & {
  stage: RpTextCleanerStage;
  min_depth?: number | null;
  max_depth?: number | null;
  flags?: string | null;
  preset_id?: string | null;
};

export interface RpCharacterCard {
  id: string;
  name: string;
  description: string;
  personality: string;
  scenario: string;
  first_mes: string;
  alternate_greetings: string[];
  mes_example: string;
  system_prompt?: string;
  post_history_instructions?: string;
  creator_notes?: string;
  tags: string[];
  avatar_data_url?: string | null;
  avatar_base64?: string | null;
  avatar_url?: string | null;
  bound_lore_pack_ids?: string[];
  cleaner_ids?: string[];
  default_preset_id?: string | null;
  is_default?: boolean;
  updated_at?: string;
  created_at?: string;
}

export interface RpUserPersona {
  id: string;
  name: string;
  description: string;
  avatar_data_url?: string | null;
  avatar_base64?: string | null;
  avatar_url?: string | null;
  is_default?: boolean;
  updated_at?: string;
  created_at?: string;
}

export interface RpSamplerSettings {
  temperature?: number | null;
  top_p?: number | null;
  top_k?: number | null;
  min_p?: number | null;
  presence_penalty?: number | null;
  frequency_penalty?: number | null;
  max_context?: number | null;
  max_tokens?: number | null;
}

export interface RpAuthorNote {
  content: string;
  depth: number;
  role: 'system' | 'user' | 'assistant' | string;
  enabled: boolean;
}

export interface RpPresetPermissions {
  browse_read?: PermissionPolicy | null;
  local_annotation?: PermissionPolicy | null;
  moderation_write?: PermissionPolicy | null;
  loop_ban_write?: PermissionPolicy | null;
  rule_management?: PermissionPolicy | null;
  notification_config?: PermissionPolicy | null;
  embedded_browser?: PermissionPolicy | null;
}

export interface RpPreset {
  id: string;
  name: string;
  description?: string;
  steps: RpPromptStep[];
  author_note?: RpAuthorNote | null;
  sampler?: RpSamplerSettings | null;
  sampling?: RpSamplerSettings | null;
  is_builtin?: boolean;
  cleaners?: RpTextCleaner[];
  cleaner_ids?: string[];
  permissions?: RpPresetPermissions | null;
  thinking_display?: string | null;
  /** 回复篇幅覆盖；null / 缺省表示跟随全局助手配置 */
  reply_length?: AssistantReplyLength | null;
  is_default?: boolean;
  updated_at?: string;
  created_at?: string;
}

/** 世界书非关键词模糊语义触发模式 */
export type LoreFuzzyMode = 'off' | 'local_bm25' | 'hybrid_llm';

/** 世界书包轻量元信息（兼容 generated 与旧版字段形态） */
export interface RpLorePackMeta {
  id?: string;
  pack_id?: string;
  name: string;
  description?: string;
  scan_depth?: number;
  token_budget?: number;
  recursive_scanning?: boolean;
  fuzzy_mode?: LoreFuzzyMode;
  fuzzy_top_k?: number;
  fuzzy_threshold?: number;
  updated_at?: string | number;
}

export interface RpLorePackSummary {
  id: string;
  pack_id?: string;
  name: string;
  description?: string;
  entry_count: number;
  scan_depth?: number;
  token_budget?: number;
  recursive_scanning?: boolean;
  shared_with_analysis?: boolean;
  enabled?: boolean;
  is_builtin?: boolean;
  character_id?: string | null;
  fuzzy_mode?: LoreFuzzyMode;
  fuzzy_top_k?: number;
  fuzzy_threshold?: number;
  updated_at?: string;
}

export interface RpOverview {
  characters: RpCharacterCard[];
  personas: RpUserPersona[];
  presets: RpPreset[];
  lore_packs: RpLorePackSummary[];
  cleaners: RpTextCleaner[];
  default_character_id: string;
  default_preset_id: string;
}

export interface AssistantSessionRpState {
  session_id?: string;
  character_id: string | null;
  persona_id: string | null;
  preset_id: string | null;
  mounted_lore_pack_ids: string[];
  active_lore_pack_ids?: string[];
  vars?: Record<string, string>;
  author_note_override?: RpAuthorNote | null;
  updated_at?: string;
}

export interface RpTriggeredLoreItem {
  id?: string;
  entry_id?: string;
  title: string;
  always_active?: boolean;
  mode?: 'constant' | 'sticky' | 'selective' | 'fuzzy_bm25' | 'fuzzy_llm' | (string & {});
  pack_id?: string | null;
  position?: string | null;
  depth?: number | null;
  matched_keywords?: string[];
  estimated_tokens?: number;
  score?: number | null;
  reason?: string | null;
}

/** 命中的统一词库/世界书引用（兼容后端 TriggeredLoreRef 与前端 RpTriggeredLoreItem） */
export type TriggeredLoreRef = RpTriggeredLoreItem;

export interface RpPromptPreviewMessage {
  role: string;
  name?: string | null;
  content: string;
  estimated_tokens?: number;
  source?: string | null;
}

export interface RpPromptPreview {
  messages: RpPromptPreviewMessage[];
  total_estimated_tokens: number;
  max_context?: number | null;
  lore_tokens?: number;
  lore_budget?: number;
  lore_token_budget?: number;
  triggered_lore: RpTriggeredLoreItem[];
  active_character_name: string | null;
  active_preset_name: string | null;
  tieba_tools_enabled: boolean;
  tieba_context_enabled: boolean;
  rp_builder_enabled?: boolean;
  web_search_enabled?: boolean;
}

export interface RpCharacterImportResult {
  card: RpCharacterCard;
  imported_lore_pack: RpLorePackSummary | null;
  imported_lore_count: number;
  imported_cleaner_count: number;
  warnings?: string[];
}

export interface RpPresetImportResult {
  preset: RpPreset;
  imported_cleaner_count: number;
  warnings?: string[];
}

export interface RpLorePackImportResult {
  meta: RpLorePackSummary;
  entry_count: number;
}

export interface RpGreetingResult {
  session_id: string;
  message: AssistantChatMessage;
}

export interface RpChatMessage extends Omit<AssistantChatMessage, 'triggered_lore'> {
  swipes?: string[];
  swipe_index?: number;
  triggered_lore?: RpTriggeredLoreItem[];
  character_id?: string | null;
  is_greeting?: boolean;
}

export interface PatchMessagePayload {
  content?: string;
  swipe_index?: number;
}

export interface PromptPreviewPayload {
  draft?: string;
  context?: JsonValue;
}

type LorePackResponse = Omit<RpLorePackSummary, 'id' | 'entry_count'> & {
  id?: string;
  entry_count?: number;
};

function normalizePack(pack: LorePackResponse, entryCount = 0): RpLorePackSummary {
  const id = pack.pack_id ?? pack.id ?? '';
  return { ...pack, id, entry_count: pack.entry_count ?? entryCount, is_builtin: pack.is_builtin ?? id.startsWith('builtin-') };
}

function normalizePreset(preset: RpPreset): RpPreset {
  return { ...preset, sampler: preset.sampling ?? preset.sampler };
}

function normalizeSession(state: AssistantSessionRpState): AssistantSessionRpState {
  return { ...state, mounted_lore_pack_ids: state.active_lore_pack_ids ?? state.mounted_lore_pack_ids ?? [] };
}

export function exportCharacterPngUrl(id: string): string {
  return `${getEndpoint().baseUrl}/api/assistant/rp/characters/${seg(id)}/export?format=png`;
}

const MAX_CARD_FILE_BYTES = 12 * 1024 * 1024;

type RawCharacterImport = Omit<RpCharacterImportResult, 'imported_lore_pack'> & { imported_lore_pack: LorePackResponse | null };

function normalizeCharacterImport(result: RawCharacterImport): RpCharacterImportResult {
  return {
    ...result,
    imported_lore_pack: result.imported_lore_pack
      ? normalizePack(result.imported_lore_pack, result.imported_lore_count)
      : null,
  };
}

/** PNG / CharX / ZIP / WebP 按原始字节上传，其余按 JSON 文本处理 */
export async function importCharacterCard(file: File): Promise<RpCharacterImportResult> {
  if (/\.(png|charx|zip|webp)$/i.test(file.name) || ['image/png', 'image/webp', 'application/zip'].includes(file.type)) {
    if (file.size <= 0) throw new Error('文件内容为空');
    if (file.size > MAX_CARD_FILE_BYTES) throw new Error(`文件过大（最大 ${MAX_CARD_FILE_BYTES / 1024 / 1024}MB）`);
    return normalizeCharacterImport(
      await postBinary<RawCharacterImport>(`/api/assistant/rp/characters/import?filename=${encodeURIComponent(file.name)}`, file),
    );
  }
  const parsed = await readImportFile(file);
  return assistantRpApi.importCharacter({ filename: parsed.filename, json: parsed.json as JsonValue });
}

export async function readCharacterAvatar(file: File): Promise<string> {
  if (!['image/png', 'image/jpeg', 'image/webp', 'image/gif'].includes(file.type)) throw new Error('请选择 PNG、JPEG、WebP 或 GIF 图片');
  if (file.size === 0 || file.size > 5 * 1024 * 1024) throw new Error('请选择 5 MB 以内的有效图片');
  const url = URL.createObjectURL(file);
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    const scale = Math.min(1, 512 / Math.max(image.naturalWidth, image.naturalHeight));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
    canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
    const context = canvas.getContext('2d');
    if (!context) throw new Error('无法读取肖像');
    context.drawImage(image, 0, 0, canvas.width, canvas.height);
    return canvas.toDataURL('image/png');
  } finally {
    URL.revokeObjectURL(url);
  }
}

export const assistantRpApi = {
  overview: async (): Promise<RpOverview> => {
    const overview = await get<Omit<RpOverview, 'lore_packs'> & { lore_packs: LorePackResponse[] }>('/api/assistant/rp/overview');
    return { ...overview, lore_packs: overview.lore_packs.map((pack) => normalizePack(pack)), presets: overview.presets.map(normalizePreset) };
  },

  // 角色卡
  listCharacters: () => get<RpCharacterCard[]>('/api/assistant/rp/characters'),
  createCharacter: (body: Partial<RpCharacterCard>) =>
    post<RpCharacterCard>('/api/assistant/rp/characters', body),
  updateCharacter: (id: string, body: Partial<RpCharacterCard>) =>
    put<RpCharacterCard>(`/api/assistant/rp/characters/${seg(id)}`, body),
  deleteCharacter: (id: string) => del(`/api/assistant/rp/characters/${seg(id)}`),
  importCharacter: async (body: { filename?: string; json?: JsonValue; png_base64?: string }) =>
    normalizeCharacterImport(
      await post<RawCharacterImport>('/api/assistant/rp/characters/import', {
        ...body,
        json: body.json === undefined ? undefined : JSON.stringify(body.json),
      }),
    ),
  importCharacterCard,
  exportCharacterPngUrl,
  exportCharacterPng: async (id: string) => {
    const { token } = getEndpoint();
    const response = await fetch(exportCharacterPngUrl(id), {
      headers: { Accept: 'image/png', ...(token ? { Authorization: `Bearer ${token}` } : {}) },
      signal: getSessionSignal(),
    });
    if (!response.ok) {
      const problem = await response.json().catch(() => null);
      throw new ApiError(problem?.error ?? STATUS_TEXT[response.status] ?? '导出失败', 'export_failed', response.status);
    }
    const blob = await response.blob();
    if (blob.type !== 'image/png') throw new Error('服务未返回 PNG 角色卡');
    return blob;
  },
  exportCharacter: (id: string) =>
    get<JsonValue>(`/api/assistant/rp/characters/${seg(id)}/export`, { format: 'json' }),

  // 用户人设
  listPersonas: () => get<RpUserPersona[]>('/api/assistant/rp/personas'),
  createPersona: (body: Partial<RpUserPersona>) =>
    post<RpUserPersona>('/api/assistant/rp/personas', body),
  updatePersona: (id: string, body: Partial<RpUserPersona>) =>
    put<RpUserPersona>(`/api/assistant/rp/personas/${seg(id)}`, body),
  deletePersona: (id: string) => del(`/api/assistant/rp/personas/${seg(id)}`),

  // 预设
  listPresets: () => get<RpPreset[]>('/api/assistant/rp/presets').then((presets) => presets.map(normalizePreset)),
  createPreset: (body: Partial<RpPreset>) =>
    post<RpPreset>('/api/assistant/rp/presets', { ...body, sampling: body.sampler ?? body.sampling }).then(normalizePreset),
  updatePreset: (id: string, body: Partial<RpPreset>) =>
    put<RpPreset>(`/api/assistant/rp/presets/${seg(id)}`, { ...body, sampling: body.sampler ?? body.sampling }).then(normalizePreset),
  deletePreset: (id: string) => del(`/api/assistant/rp/presets/${seg(id)}`),
  importPreset: (body: { name?: string; json: JsonValue }) =>
    post<RpPresetImportResult>('/api/assistant/rp/presets/import', { ...body, json: JSON.stringify(body.json) })
      .then((result) => ({ ...result, preset: normalizePreset(result.preset) })),
  exportPreset: (id: string) =>
    get<JsonValue>(`/api/assistant/rp/presets/${seg(id)}/export`),

  // 统一世界书 / 词库包
  listLorePacks: () => get<LorePackResponse[]>('/api/assistant/rp/lore-packs').then((packs) => packs.map((pack) => normalizePack(pack))),
  createLorePack: (body: {
    name: string;
    description?: string;
    id?: string;
    fuzzy_mode?: LoreFuzzyMode;
    fuzzy_top_k?: number;
    fuzzy_threshold?: number;
  }) => post<LorePackResponse>('/api/assistant/rp/lore-packs', body).then((pack) => normalizePack(pack)),
  updateLorePack: (packId: string, body: RpLorePackSummary) =>
    put<LorePackResponse>(`/api/assistant/rp/lore-packs/${seg(packId)}`, body)
      .then((pack) => normalizePack(pack, body.entry_count)),
  deleteLorePack: (packId: string) =>
    del(`/api/assistant/rp/lore-packs/${seg(packId)}`),
  importLorePack: (body: { name?: string; json: JsonValue }) =>
    post<Omit<RpLorePackImportResult, 'meta'> & { meta: LorePackResponse }>('/api/assistant/rp/lore-packs/import', {
      ...body, json: JSON.stringify(body.json),
    }).then((result) => ({ ...result, meta: normalizePack(result.meta, result.entry_count) })),
  exportLorePack: (packId: string) =>
    get<JsonValue>(`/api/assistant/rp/lore-packs/${seg(packId)}/export`),

  // 统一词条 & 正则脚本（复用现有 /api/rules/*）
  listLore: () => get<RpLoreEntry[]>('/api/rules/lore'),
  saveLore: ({ whole_word, ...body }: RpLoreEntry) =>
    post<RpLoreEntry>('/api/rules/lore', { ...body, match_whole_words: whole_word ?? body.match_whole_words }),
  deleteLore: (id: string) => del(`/api/rules/lore/${seg(id)}`),
  listCleaners: () => get<RpTextCleaner[]>('/api/rules/cleaners'),
  saveCleaner: (body: RpTextCleaner) => post<RpTextCleaner>('/api/rules/cleaners', body),
  deleteCleaner: (id: string) => del(`/api/rules/cleaners/${seg(id)}`),

  // 会话配置、提示词预览、开场白
  getSessionRp: (sessionId: string) =>
    get<AssistantSessionRpState>(`/api/assistant/sessions/${seg(sessionId)}/rp`).then(normalizeSession),
  updateSessionRp: (sessionId: string, body: Partial<AssistantSessionRpState>) =>
    put<AssistantSessionRpState>(`/api/assistant/sessions/${seg(sessionId)}/rp`, {
      ...body, active_lore_pack_ids: body.mounted_lore_pack_ids,
    }).then(normalizeSession),
  promptPreview: (sessionId: string, body: PromptPreviewPayload = {}) =>
    post<RpPromptPreview>(`/api/assistant/sessions/${seg(sessionId)}/prompt-preview`, body),
  applyGreeting: (sessionId: string, body: { character_id: string; swipe_index?: number }) =>
    post<RpGreetingResult>(`/api/assistant/sessions/${seg(sessionId)}/greeting`, body),

  // 消息编辑 / 删除 / 重生成
  patchMessage: (sessionId: string, messageId: string, body: PatchMessagePayload) =>
    patch<RpChatMessage>(
      `/api/assistant/sessions/${seg(sessionId)}/messages/${seg(messageId)}`,
      body,
    ),
  deleteMessage: (sessionId: string, messageId: string, truncateAfter = false) =>
    del(
      `/api/assistant/sessions/${seg(sessionId)}/messages/${seg(messageId)}?truncate_after=${truncateAfter ? 'true' : 'false'}`,
    ) as unknown as Promise<{ deleted_count: number }>,
  regenerateMessageStream: (
    sessionId: string,
    messageId: string,
    context: JsonValue | null,
    onEvent: (event: AssistantStreamEvent) => void,
    signal?: AbortSignal,
  ) =>
    streamAssistantSse(
      `/api/assistant/sessions/${seg(sessionId)}/messages/${seg(messageId)}/regenerate`,
      { context: context ?? undefined },
      onEvent,
      signal,
    ),
};
