import type { LoreFuzzyMode, RpCharacterCard, RpPresetPermissions, TriggeredLoreRef } from '../../api/assistant-rp';
import type { AssistantPermissions, PermissionPolicy } from '../../types';

/**
 * 统一 AI 显示变换与导入导出纯函数工具。
 * 保持零 Svelte/DOM 依赖以便 node --test 直接导入验证；
 * 输出结果始终交给 MarkdownText 或纯文本渲染，绝不使用原始 HTML 注入。
 */

export interface SearchableOption {
  value: string;
  label: string;
  subtitle?: string;
  badge?: string;
  avatarUrl?: string;
  keywords?: readonly string[];
}

export function filterSearchableOptions<T extends SearchableOption>(
  options: readonly T[],
  query: string,
  maxVisible = 50,
): { items: T[]; remaining: number } {
  const limit = Number.isFinite(maxVisible) ? Math.max(0, Math.floor(maxVisible)) : 50;
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!terms.length) {
    return { items: options.slice(0, limit), remaining: Math.max(0, options.length - limit) };
  }

  const items: T[] = [];
  let remaining = 0;
  for (const option of options) {
    const searchable = [option.label, option.subtitle, option.badge, option.value, ...(option.keywords ?? [])]
      .join(' ').toLowerCase();
    if (!terms.every((term) => searchable.includes(term))) continue;
    if (items.length < limit) items.push(option);
    else remaining += 1;
  }
  return { items, remaining };
}

export function characterAvatarUrl(card: RpCharacterCard): string | undefined {
  return card.avatar_data_url || card.avatar_url ||
    (card.avatar_base64 ? `data:image/png;base64,${card.avatar_base64}` : undefined);
}

export function characterOption(card: RpCharacterCard, badge?: string): SearchableOption {
  return {
    value: card.id,
    label: card.id === 'builtin-kurisu' ? '牧濑红莉栖 (Amadeus)' : card.name || '未命名',
    subtitle: card.description,
    avatarUrl: characterAvatarUrl(card),
    keywords: card.tags,
    badge: badge ?? (card.id.startsWith('builtin-') ? '内置' : undefined),
  };
}

const MAX_REGEX_INPUT_LEN = 40_000;
const MAX_REGEX_PATTERN_LEN = 512;
const MAX_OUTPUT_LEN = 80_000;

export interface CleanerLike {
  enabled: boolean;
  stage: string;
  pattern: string;
  replacement: string;
  is_regex: boolean;
  order?: number | null;
  flags?: string | null;
  min_depth?: number | null;
  max_depth?: number | null;
}

export interface StepLike {
  enabled: boolean;
  marker?: string | null;
  name?: string;
}

export interface PresetLike {
  steps?: StepLike[] | null;
}

export interface ApplyCleanerOptions {
  /** 消息距末尾的深度（0 表示最新一条） */
  depth?: number;
}

function sanitizeRegexFlags(raw?: string | null): string {
  const allowed = new Set(['g', 'i', 'm', 's', 'u']);
  const out = new Set<string>(['g']);
  if (raw) {
    for (const ch of raw.toLowerCase()) {
      if (allowed.has(ch)) out.add(ch);
    }
  }
  return [...out].join('');
}

/**
 * 与后端 `scope_rp_cleaners` 一致：全局规则照常生效；随角色卡 / 预设导入的脚本（带 `pack_id`）
 * 仅当被当前角色或预设引用，或其 `pack_id` 指向当前角色、预设、已绑定 / 挂载的世界书包时生效。
 */
export function scopeRpCleaners<T extends { id?: string; pack_id?: string | null }>(
  cleaners: readonly T[],
  active: {
    character?: { id: string; cleaner_ids?: string[]; bound_lore_pack_ids?: string[] } | null;
    preset?: { id?: string; cleaner_ids?: string[] } | null;
    mountedPackIds?: readonly string[];
  },
): T[] {
  const { character, preset } = active;
  const referenced = new Set([...(character?.cleaner_ids ?? []), ...(preset?.cleaner_ids ?? [])]);
  const sources = new Set([
    character?.id,
    preset?.id,
    ...(character?.bound_lore_pack_ids ?? []),
    ...(active.mountedPackIds ?? []),
  ]);
  return cleaners.filter(
    (c) => !c.pack_id || (c.id !== undefined && referenced.has(c.id)) || sources.has(c.pack_id),
  );
}

/**
 * 安全执行启用中的 ai_display 正则/文本替换规则。
 * 任何非法正则或超长输出都会安全跳过/截断，不会崩溃或造成无限膨胀。
 */
export function applyAiDisplayCleaners(
  input: string,
  cleaners: readonly CleanerLike[] | null | undefined,
  opts: ApplyCleanerOptions = {},
): string {
  if (!input || !cleaners?.length) return input;
  const active = cleaners
    .filter((c) => c && c.enabled && c.stage === 'ai_display' && typeof c.pattern === 'string' && c.pattern.length > 0)
    .filter((c) => {
      if (opts.depth === undefined) return true;
      if (typeof c.min_depth === 'number' && opts.depth < c.min_depth) return false;
      if (typeof c.max_depth === 'number' && opts.depth > c.max_depth) return false;
      return true;
    })
    .toSorted((a, b) => (a.order ?? 0) - (b.order ?? 0));

  if (!active.length) return input;

  let current = input.length > MAX_REGEX_INPUT_LEN ? input.slice(0, MAX_REGEX_INPUT_LEN) : input;
  for (const rule of active) {
    if (rule.pattern.length > MAX_REGEX_PATTERN_LEN) continue;
    const replacement = typeof rule.replacement === 'string' ? rule.replacement : '';
    try {
      let next: string;
      if (rule.is_regex) {
        const flags = sanitizeRegexFlags(rule.flags);
        const re = new RegExp(rule.pattern, flags);
        next = current.replace(re, replacement);
      } else {
        next = current.replaceAll(rule.pattern, () => replacement);
      }
      if (next.length > MAX_OUTPUT_LEN) {
        next = next.slice(0, MAX_OUTPUT_LEN);
      }
      current = next;
    } catch {
      // 忽略异常正则，保证对话显示不受影响
    }
  }
  return current;
}

/**
 * 判断预设是否启用了贴吧工具表（tiebaTools）。
 * - 若预设包含 tiebaTools 标记条目，按其 enabled 状态决定；
 * - 若预设未显式声明 tiebaTools 标记，默认视为开启以兼容旧预设。
 */
export function presetToolsEnabled(preset: PresetLike | null | undefined): boolean {
  const steps = preset?.steps;
  if (!Array.isArray(steps) || steps.length === 0) return true;
  const markers = steps.filter((s) => s && s.marker === 'tiebaTools');
  if (!markers.length) return true;
  return markers.some((s) => Boolean(s.enabled));
}

/** 判断预设是否启用了贴吧页面上下文（tiebaContext）。 */
export function presetContextEnabled(preset: PresetLike | null | undefined): boolean {
  const steps = preset?.steps;
  if (!Array.isArray(steps) || steps.length === 0) return true;
  const markers = steps.filter((s) => s && s.marker === 'tiebaContext');
  if (!markers.length) return true;
  return markers.some((s) => Boolean(s.enabled));
}

export type RpPermissionDomain =
  | 'browse_read'
  | 'local_annotation'
  | 'moderation_write'
  | 'loop_ban_write'
  | 'rule_management'
  | 'notification_config'
  | 'embedded_browser';

export const RP_PERMISSION_DOMAINS: readonly RpPermissionDomain[] = [
  'browse_read',
  'local_annotation',
  'moderation_write',
  'loop_ban_write',
  'rule_management',
  'notification_config',
  'embedded_browser',
] as const;

export const RP_WRITE_PERMISSION_DOMAINS: readonly RpPermissionDomain[] = [
  'local_annotation',
  'moderation_write',
  'loop_ban_write',
  'rule_management',
  'notification_config',
] as const;

const WRITE_DOMAIN_SET = new Set<RpPermissionDomain>(RP_WRITE_PERMISSION_DOMAINS);

/** 策略严格度秩：disabled=2 > confirm=1 > direct=0 */
export function policyRank(p: PermissionPolicy): number {
  switch (p) {
    case 'disabled':
      return 2;
    case 'confirm':
      return 1;
    case 'direct':
    default:
      return 0;
  }
}

/** 计算全局策略在指定域上的实际生效值（只读模式锁定 5 个写域为 disabled） */
export function effectiveGlobalPolicy(
  global: AssistantPermissions,
  domain: RpPermissionDomain,
): PermissionPolicy {
  if (global.read_only_lock && WRITE_DOMAIN_SET.has(domain)) {
    return 'disabled';
  }
  return global[domain];
}

/** 预设权限钳位：只允许收紧，永不放宽超过全局上限 */
export function clampPermissionPolicy(
  global: PermissionPolicy,
  override?: PermissionPolicy | null,
): PermissionPolicy {
  if (!override) return global;
  return policyRank(override) >= policyRank(global) ? override : global;
}

/** 计算全局权限与预设覆盖叠加后的最终有效权限 */
export function effectivePresetPermissions(
  global: AssistantPermissions,
  override?: RpPresetPermissions | null,
): AssistantPermissions {
  return {
    read_only_lock: global.read_only_lock,
    browse_read: clampPermissionPolicy(
      effectiveGlobalPolicy(global, 'browse_read'),
      override?.browse_read,
    ),
    local_annotation: clampPermissionPolicy(
      effectiveGlobalPolicy(global, 'local_annotation'),
      override?.local_annotation,
    ),
    moderation_write: clampPermissionPolicy(
      effectiveGlobalPolicy(global, 'moderation_write'),
      override?.moderation_write,
    ),
    loop_ban_write: clampPermissionPolicy(
      effectiveGlobalPolicy(global, 'loop_ban_write'),
      override?.loop_ban_write,
    ),
    rule_management: clampPermissionPolicy(
      effectiveGlobalPolicy(global, 'rule_management'),
      override?.rule_management,
    ),
    notification_config: clampPermissionPolicy(
      effectiveGlobalPolicy(global, 'notification_config'),
      override?.notification_config,
    ),
    embedded_browser: clampPermissionPolicy(
      effectiveGlobalPolicy(global, 'embedded_browser'),
      override?.embedded_browser,
    ),
  };
}

/** 候选策略是否未超出全局上限（更宽松的选项返回 false） */
export function isPresetOptionAllowedByGlobal(
  globalPolicy: PermissionPolicy,
  candidate: PermissionPolicy,
): boolean {
  return policyRank(candidate) >= policyRank(globalPolicy);
}

/** 统计预设中显式覆盖的权限域数量 */
export function countPresetPermissionOverrides(
  override?: RpPresetPermissions | null,
): number {
  if (!override) return 0;
  let count = 0;
  for (const domain of RP_PERMISSION_DOMAINS) {
    if (override[domain]) count += 1;
  }
  return count;
}

/** 判断预设是否启用了角色卡工坊工具（rpBuilder），未声明时默认关闭 */
export function presetRpBuilderEnabled(preset: PresetLike | null | undefined): boolean {
  const steps = preset?.steps;
  if (!Array.isArray(steps) || steps.length === 0) return false;
  const markers = steps.filter((s) => s && s.marker === 'rpBuilder');
  if (!markers.length) return false;
  return markers.some((s) => Boolean(s.enabled));
}

/** 判断预设是否启用了联网搜索工具（webSearch），未声明时默认关闭 */
export function presetWebSearchEnabled(preset: PresetLike | null | undefined): boolean {
  const steps = preset?.steps;
  if (!Array.isArray(steps) || steps.length === 0) return false;
  const markers = steps.filter((s) => s && s.marker === 'webSearch');
  if (!markers.length) return false;
  return markers.some((s) => Boolean(s.enabled));
}

export const STEP_MARKER_META: Record<
  string,
  { badge: string; shortBadge: string; description: string }
> = {
  tiebaTools: {
    badge: '🔧 工具',
    shortBadge: '🔧 工具',
    description: '控制是否向模型开放贴吧查询与处置工具。',
  },
  tiebaContext: {
    badge: '📌 贴吧',
    shortBadge: '📌 贴吧',
    description: '控制是否自动注入当前正在浏览的贴吧/帖子上下文。',
  },
  rpBuilder: {
    badge: '✨ 角色工坊',
    shortBadge: '✨ 工坊',
    description: '角色卡与世界书创作工具',
  },
  webSearch: {
    badge: '🌐 联网搜索',
    shortBadge: '🌐 联网',
    description: '开启后允许联网搜索公开网页与百科资料，关闭后彻底断开外网搜索',
  },
};

/** 提示词步骤标记短徽章 */
export function stepMarkerBadge(marker?: string | null): string | null {
  switch (marker) {
    case 'tiebaTools':
      return STEP_MARKER_META.tiebaTools.badge;
    case 'tiebaContext':
      return STEP_MARKER_META.tiebaContext.badge;
    case 'rpBuilder':
      return STEP_MARKER_META.rpBuilder.badge;
    case 'webSearch':
      return STEP_MARKER_META.webSearch.badge;
    case 'charDescription':
    case 'charPersonality':
    case 'scenario':
    case 'personaDescription':
    case 'character':
      return '🎭 角色';
    case 'worldInfoBefore':
    case 'worldInfoAfter':
    case 'lore':
      return '📖 世界书';
    case 'chatHistory':
    case 'dialogueExamples':
      return '💬 历史';
    case 'authorNote':
      return '📝 附注';
    default:
      return null;
  }
}

/** 世界书插入位置短标签 */
export function formatLorePosition(position?: string | null, depth?: number | null, role?: string | null): string {
  switch (position) {
    case 'after_char':
      return '角色后';
    case 'an_top':
      return '附注前';
    case 'an_bottom':
      return '附注后';
    case 'at_depth': {
      const level = typeof depth === 'number' && Number.isFinite(depth) ? Math.max(0, Math.round(depth)) : 4;
      const label = role === 'assistant' ? '助手' : role === 'user' ? '用户' : '系统';
      return `@D${level}·${label}`;
    }
    case 'before_char':
    default:
      return '角色前';
  }
}

export type LoreLampFilter = 'all' | 'constant' | 'selective' | 'disabled';

export interface LoreEntryFilterLike {
  title?: string | null;
  content?: string | null;
  primary_keywords?: readonly string[] | null;
  secondary_keywords?: readonly string[] | null;
  always_active?: boolean;
  enabled?: boolean;
}

export interface TriggeredLoreBadge {
  dot: '🔵' | '📌' | '🟢' | '🟣';
  label: '常驻' | '粘性延续' | '关键词' | '模糊' | '模型联想';
  detail?: string;
}

export interface PaginatedLoreResult<T> {
  items: T[];
  page: number;
  totalPages: number;
  total: number;
}

/** 模糊触发模式中文标签 */
export function fuzzyModeLabel(mode?: LoreFuzzyMode | null): string {
  switch (mode) {
    case 'off':
      return '关闭';
    case 'hybrid_llm':
      return '模型联想';
    case 'local_bm25':
    default:
      return '本地语义';
  }
}

/** 命中世界书条目的徽章元数据（🔵 常驻 / 🟢 关键词 / 🟣 模糊 / 🟣 模型联想） */
export function triggeredLoreBadge(ref: Pick<TriggeredLoreRef, 'mode' | 'always_active' | 'score' | 'reason'>): TriggeredLoreBadge {
  const parts: string[] = [];
  if (typeof ref.score === 'number' && Number.isFinite(ref.score)) {
    parts.push(ref.score.toFixed(2));
  }
  const trimmedReason = typeof ref.reason === 'string' ? ref.reason.trim() : '';
  if (trimmedReason) {
    parts.push(trimmedReason);
  }
  const detail = parts.length > 0 ? parts.join(' · ') : undefined;

  switch (ref.mode) {
    case 'fuzzy_llm':
      return { dot: '🟣', label: '模型联想', detail };
    case 'fuzzy_bm25':
      return { dot: '🟣', label: '模糊', detail };
    case 'constant':
      return { dot: '🔵', label: '常驻', detail };
    case 'sticky':
      return { dot: '📌', label: '粘性延续', detail };
    case 'selective':
      return { dot: '🟢', label: '关键词', detail };
    default:
      return ref.always_active
        ? { dot: '🔵', label: '常驻', detail }
        : { dot: '🟢', label: '关键词', detail };
  }
}

/** 高效筛选世界书词条（支持按灯色/启用状态与标题、主/次关键词、正文大小写不敏感匹配） */
export function filterLoreEntries<T extends LoreEntryFilterLike>(
  entries: readonly T[],
  query = '',
  lampFilter: LoreLampFilter = 'all',
): T[] {
  const q = query.trim().toLowerCase();
  const hasQuery = q.length > 0;
  const out: T[] = [];

  for (let i = 0; i < entries.length; i += 1) {
    const entry = entries[i];
    if (lampFilter === 'disabled') {
      if (entry.enabled !== false) continue;
    } else if (lampFilter === 'constant') {
      if (entry.enabled === false || !entry.always_active) continue;
    } else if (lampFilter === 'selective') {
      if (entry.enabled === false || Boolean(entry.always_active)) continue;
    }

    if (hasQuery) {
      let matched = false;
      if (entry.title && entry.title.toLowerCase().includes(q)) {
        matched = true;
      } else if (entry.primary_keywords?.some((kw) => kw && kw.toLowerCase().includes(q))) {
        matched = true;
      } else if (entry.secondary_keywords?.some((kw) => kw && kw.toLowerCase().includes(q))) {
        matched = true;
      } else if (entry.content && entry.content.toLowerCase().includes(q)) {
        matched = true;
      }
      if (!matched) continue;
    }

    out.push(entry);
  }

  return out;
}

/** 对世界书词条数组执行安全分页切片 */
export function paginateLoreEntries<T>(
  entries: readonly T[],
  page = 1,
  pageSize = 30,
): PaginatedLoreResult<T> {
  const total = entries.length;
  const safeSize = Math.max(1, Math.floor(Number(pageSize) || 30));
  const totalPages = Math.max(1, Math.ceil(total / safeSize));
  const rawPage = Math.floor(Number(page) || 1);
  const safePage = Math.min(totalPages, Math.max(1, rawPage));
  const start = (safePage - 1) * safeSize;
  return {
    items: entries.slice(start, start + safeSize),
    page: safePage,
    totalPages,
    total,
  };
}

/** 世界书次关键词逻辑中文标签 */
export function formatSecondaryLogic(logic?: string | null): string {
  switch (logic) {
    case 'and_all':
      return '全部';
    case 'not_any':
      return '均不含';
    case 'not_all':
      return '不全含';
    case 'and_any':
    default:
      return '任一';
  }
}

/** 清洗/正则脚本作用阶段中文标签 */
export function formatCleanerStage(stage?: string | null): string {
  switch (stage) {
    case 'ai_display':
      return '仅显示';
    case 'prompt_only':
      return '提示词';
    case 'user_input':
      return '用户输入';
    case 'post_model':
      return '模型后';
    case 'pre_match':
    default:
      return '匹配前';
  }
}

export const RP_CLEANER_STAGES = [
  { value: 'ai_display', label: '仅显示', hint: '只在界面渲染回复时生效，不改变发送给模型的历史' },
  { value: 'prompt_only', label: '提示词', hint: '发送给模型前处理提示词文本' },
  { value: 'user_input', label: '用户输入', hint: '用户消息进入上下文前处理' },
  { value: 'pre_match', label: '匹配前', hint: '巡检规则匹配前去掉干扰字符' },
  { value: 'post_model', label: '模型后', hint: '整理模型给出的判断理由' },
] as const;

export interface ParsedImportPayload {
  kind: 'json' | 'png';
  filename: string;
  json?: unknown;
  png_base64?: string;
}

const MAX_IMPORT_BYTES = 12 * 1024 * 1024;

/** ArrayBuffer -> 纯 Base64（不依赖 DOM FileReader，便于单测） */
export function arrayBufferToBase64(buffer: ArrayBuffer): string {
  const bytes = new Uint8Array(buffer);
  let binary = '';
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunk));
  }
  return btoa(binary);
}

/** 校验并解析 JSON 文本 */
export function parseImportJsonText(text: string): unknown {
  const trimmed = text.trim();
  if (!trimmed) throw new Error('文件内容为空');
  return JSON.parse(trimmed);
}

/** 统一读取导入文件（支持 .json 与 .png） */
export async function readImportFile(
  file: File,
  opts: { allowPng?: boolean; maxBytes?: number } = {},
): Promise<ParsedImportPayload> {
  const maxBytes = opts.maxBytes ?? MAX_IMPORT_BYTES;
  if (file.size <= 0) throw new Error('文件内容为空');
  if (file.size > maxBytes) {
    throw new Error(`文件过大（最大 ${Math.round(maxBytes / 1024 / 1024)}MB）`);
  }
  const lower = (file.name || '').toLowerCase();
  const isPng = file.type === 'image/png' || lower.endsWith('.png');
  if (isPng) {
    if (!opts.allowPng) throw new Error('请选择 JSON 文件');
    const buf = await file.arrayBuffer();
    const bytes = new Uint8Array(buf);
    const hasPngMagic =
      bytes.length >= 8 &&
      bytes[0] === 0x89 &&
      bytes[1] === 0x50 &&
      bytes[2] === 0x4e &&
      bytes[3] === 0x47;
    if (!hasPngMagic) throw new Error('不是有效的 PNG 图片文件');
    return {
      kind: 'png',
      filename: file.name || 'character.png',
      png_base64: arrayBufferToBase64(buf),
    };
  }
  const text = await file.text();
  return {
    kind: 'json',
    filename: file.name || 'export.json',
    json: parseImportJsonText(text),
  };
}

/** 安全文件名转换 */
export function sanitizeExportFilename(raw: string, fallback = 'export'): string {
  const cleaned = raw.trim().replace(/[\\/:*?"<>|]+/g, '_').replace(/\s+/g, '_');
  const base = cleaned || fallback;
  return base.toLowerCase().endsWith('.json') ? base : `${base}.json`;
}

/** 触发 JSON 文件下载 */
export function triggerJsonDownload(filename: string, payload: unknown): void {
  const blob = new Blob([JSON.stringify(payload, null, 2)], { type: 'application/json' });
  triggerBlobDownload(sanitizeExportFilename(filename), blob);
}

export function triggerBlobDownload(filename: string, blob: Blob): void {
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement('a');
  anchor.href = url;
  anchor.download = filename;
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
}
