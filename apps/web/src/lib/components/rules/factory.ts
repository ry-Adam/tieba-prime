import type { LoreEntry, PromptStep, RulePreset, RuleScope, TextCleaner } from '$lib/types';
import { newId } from '$lib/utils/format';

const now = () => new Date().toISOString();
const LORE_TIMING_DEFAULTS = { sticky: 0, cooldown: 0, delay: 0 };

export function newStep(order: number): PromptStep {
  return {
    id: newId(), name: '新步骤', role: 'system', enabled: true, pinned_position: 'before_context', content: '',
    order, marker: null, injection_depth: 0, injection_order: 100,
  };
}

export function newPreset(scope: RuleScope): RulePreset {
  const patrol = scope === 'forum_patrol';
  return {
    id: newId(),
    name: { browse_control: '新的显示方案', interest_radar: '新的兴趣雷达', forum_patrol: '新的巡检方案' }[scope],
    description: '',
    scope,
    enabled: false,
    // 新的巡检方案先演练，确认判断靠谱再正式处置
    dry_run: patrol,
    forum_fids: [],
    quick_condition: {
      keywords: [],
      regex_patterns: [],
      max_author_level: null,
      min_author_level: null,
      ip_locations: [],
      user_tags: [],
      content_types: ['thread', 'post', 'comment'],
      has_images: null,
      has_external_links: null,
      min_thread_age_days: null,
      min_inactive_days: null,
      flood_max_replies: null,
      flood_window_secs: null,
      detect_qr_code: false,
      qr_content_patterns: [],
    },
    use_ai_review: patrol,
    model_role: 'fast',
    auto_execute_confidence: 0.95,
    review_confidence: 0.6,
    max_actions_per_10min: 10,
    steps: patrol
      ? [
          {
            ...newStep(0),
            name: '判断标准',
            pinned_position: 'top',
            content: '你在帮吧务审核贴吧内容。依据吧规判断下面的发言是否违规；拿不准时按不违规处理，并说明理由。',
          },
        ]
      : [],
    action: {
      display_mode: scope === 'browse_control' ? 'collapsed' : scope === 'interest_radar' ? 'highlighted' : null,
      badge_label: null,
      badge_tone: null,
      moderation_action: patrol ? 'review' : 'none',
      block_days: null,
      cascade_thread_if_op: false,
      reason_template: '',
      notify_event: scope === 'interest_radar' ? 'interest_radar_hit' : null,
    },
    updated_at: now(),
  };
}

export function newLore(overrides: Partial<LoreEntry> = {}): LoreEntry {
  return {
    id: newId(),
    title: '',
    category: '吧规',
    enabled: true,
    always_active: false,
    primary_keywords: [],
    secondary_keywords: [],
    secondary_logic: 'and_any',
    is_regex: false,
    priority: 100,
    content: '',
    shared_with_assistant: true,
    updated_at: now(),
    scope: 'global',
    fid: null,
    pack_id: null,
    builtin_version: 0,
    user_modified: true,
    shared_with_analysis: true,
    positive_examples: [],
    negative_examples: [],
    position: 'before_char',
    depth: 4,
    role: 'system',
    case_sensitive: false,
    match_whole_words: false,
    probability: 100,
    exclude_recursion: false,
    prevent_recursion: false,
    ...LORE_TIMING_DEFAULTS,
    ...overrides,
  };
}

export function newCleaner(order: number): TextCleaner {
  return {
    id: newId(), name: '', enabled: true, stage: 'pre_match', pattern: '', replacement: '', is_regex: false, order,
    trim_strings: [], min_depth: null, max_depth: null, pack_id: null,
  };
}

const isObject = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** 只取字段类型与默认方案一致的部分，来历不明的文件不会带进残缺数据 */
function mergeKnown<T>(base: T, input: unknown): T {
  if (!isObject(base) || !isObject(input)) return base;
  const out: Record<string, unknown> = { ...base };
  for (const [key, fallback] of Object.entries(base)) {
    const value = input[key];
    if (value === undefined) continue;
    if (fallback === null) {
      if (value === null || typeof value !== 'object') out[key] = value;
    } else if (Array.isArray(fallback)) {
      if (Array.isArray(value)) out[key] = value;
    } else if (isObject(fallback)) out[key] = mergeKnown(fallback, value);
    else if (typeof value === typeof fallback) out[key] = value;
  }
  return out as T;
}

/** 导入的方案一律换新编号并保持停用，避免覆盖现有方案或一导入就开始处置 */
export function parsePresets(text: string): RulePreset[] {
  const raw: unknown = JSON.parse(text);
  const scopes: RuleScope[] = ['browse_control', 'interest_radar', 'forum_patrol'];
  return (Array.isArray(raw) ? raw : [raw]).flatMap((item) => {
    if (!isObject(item) || typeof item.name !== 'string' || !scopes.includes(item.scope as RuleScope)) return [];
    const merged = mergeKnown(newPreset(item.scope as RuleScope), item);
    return [
      {
        ...merged,
        id: newId(),
        enabled: false,
        forum_fids: merged.forum_fids.filter((f) => typeof f === 'number'),
        steps: merged.steps.filter(isObject).map((step, i) => ({ ...mergeKnown(newStep(i), step), id: newId(), order: i })),
        updated_at: now(),
      },
    ];
  });
}
