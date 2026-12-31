<script lang="ts">
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ArrowRight from 'lucide-svelte/icons/arrow-right';
  import BookMarked from 'lucide-svelte/icons/book-marked';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import { api, errorText } from '$lib/api';
  import ForumAnalysisProfileModal from '$lib/components/forum/ForumAnalysisProfileModal.svelte';
  import TeachKnowledgeModal from '$lib/components/knowledge/TeachKnowledgeModal.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type {
    AnalysisHintLevel,
    Forum,
    ForumAnalysisProfile,
    HistoryAnalysisResult,
    JsonValue,
  } from '$lib/types';
  import { forumTitle, timeAgo } from '$lib/utils/format';
  import { readCachedDossierMaterial } from './DossierPane.svelte';

  let {
    portrait,
    onAskAssistant,
  }: {
    portrait: string;
    onAskAssistant?: (customQuestion?: string) => void;
  } = $props();

  const activeForumFid = $derived(
    workspace.active?.kind === 'forum' ? workspace.active.fid : 0,
  );

  let profiles = $state<ForumAnalysisProfile[]>([]);
  let selectedFid = $state<number>(0);
  let quickResult = $state<HistoryAnalysisResult | null>(null);
  let deepResult = $state<HistoryAnalysisResult | null>(null);
  let quickLoading = $state(false);
  let deepLoading = $state(false);
  let quickError = $state<string | null>(null);
  let deepError = $state<string | null>(null);
  let profileModalOpen = $state(false);
  let teachModalOpen = $state(false);
  let teachSampleText = $state('');

  function openTeachModal() {
    teachSampleText = (activeResult?.evidences ?? [])
      .slice(0, 2)
      .map((ev) => ev.snippet)
      .filter(Boolean)
      .join('\n');
    teachModalOpen = true;
  }
  let askingAssistant = $state(false);
  let seq = 0;

  const activeResult = $derived(deepResult ?? quickResult);
  const selectedProfile = $derived(profiles.find((p) => p.fid === selectedFid) ?? null);
  const isGeneralMode = $derived(
    !selectedProfile ||
      !selectedProfile.enabled ||
      !selectedProfile.dimensions.some((d) => d.enabled),
  );
  const targetForum = $derived<Forum | null>(
    selectedFid > 0 ? (data.forum(selectedFid) ?? data.managed.find((f) => f.fid === selectedFid) ?? null) : null,
  );

  const hintMeta = $derived.by<{ label: string; tone: 'neutral' | 'warn' | 'accent' | 'danger' | 'success' }>(() => {
    const level: AnalysisHintLevel | undefined = activeResult?.overall_hint;
    switch (level) {
      case 'high':
        return { label: '需重点核实', tone: 'danger' };
      case 'medium':
        return { label: '存在关联线索', tone: 'warn' };
      case 'low':
        return { label: '轻微关联线索', tone: 'accent' };
      case 'none':
      default:
        return { label: '未见明显异常线索', tone: 'success' };
    }
  });

  const noModelConfigured = $derived(
    !!deepError && /模型|provider|api.?key|未配置|密钥/i.test(deepError),
  );

  const MULTI_TZ_REGIONS: Array<[string, string, string, number, number]> = [
    ['美国', '美国', 'UTC-8~UTC-5', -480, -300],
    ['加拿大', '加拿大', 'UTC-8~UTC-3.5', -480, -210],
    ['澳大利亚', '澳大利亚', 'UTC+8~UTC+11', 480, 660],
    ['澳洲', '澳大利亚', 'UTC+8~UTC+11', 480, 660],
    ['俄罗斯', '俄罗斯', 'UTC+2~UTC+12', 120, 720],
    ['巴西', '巴西', 'UTC-5~UTC-3', -300, -180],
  ];
  const UTC8_REGIONS = [
    '北京', '上海', '天津', '重庆', '河北', '山西', '辽宁', '吉林', '黑龙江', '江苏',
    '浙江', '安徽', '福建', '江西', '山东', '河南', '湖北', '湖南', '广东', '海南',
    '四川', '贵州', '云南', '陕西', '甘肃', '青海', '台湾', '内蒙古', '广西', '西藏',
    '宁夏', '新疆', '香港', '澳门', '新加坡', '马来西亚', '菲律宾',
  ];
  const OVERSEAS_FIXED: Array<[string, string, string, number]> = [
    ['日本', '日本', 'UTC+9', 540],
    ['韩国', '韩国', 'UTC+9', 540],
    ['泰国', '泰国', 'UTC+7', 420],
    ['越南', '越南', 'UTC+7', 420],
    ['柬埔寨', '柬埔寨', 'UTC+7', 420],
    ['老挝', '老挝', 'UTC+7', 420],
    ['印度', '印度', 'UTC+5:30', 330],
    ['阿联酋', '阿联酋', 'UTC+4', 240],
    ['迪拜', '迪拜', 'UTC+4', 240],
  ];
  const OVERSEAS_DST: Array<[string, string, string, number, number]> = [
    ['英国', '英国', 'UTC+0/+1', 0, 60],
    ['爱尔兰', '爱尔兰', 'UTC+0/+1', 0, 60],
    ['葡萄牙', '葡萄牙', 'UTC+0/+1', 0, 60],
    ['德国', '德国', 'UTC+1/+2', 60, 120],
    ['法国', '法国', 'UTC+1/+2', 60, 120],
    ['意大利', '意大利', 'UTC+1/+2', 60, 120],
    ['西班牙', '西班牙', 'UTC+1/+2', 60, 120],
    ['荷兰', '荷兰', 'UTC+1/+2', 60, 120],
    ['比利时', '比利时', 'UTC+1/+2', 60, 120],
    ['瑞士', '瑞士', 'UTC+1/+2', 60, 120],
    ['奥地利', '奥地利', 'UTC+1/+2', 60, 120],
    ['瑞典', '瑞典', 'UTC+1/+2', 60, 120],
    ['挪威', '挪威', 'UTC+1/+2', 60, 120],
    ['丹麦', '丹麦', 'UTC+1/+2', 60, 120],
    ['波兰', '波兰', 'UTC+1/+2', 60, 120],
    ['捷克', '捷克', 'UTC+1/+2', 60, 120],
    ['匈牙利', '匈牙利', 'UTC+1/+2', 60, 120],
    ['新西兰', '新西兰', 'UTC+12/+13', 720, 780],
  ];

  interface TzInfo {
    ip_location: string;
    kind: 'cst' | 'overseas_single' | 'multi_timezone' | 'unknown';
    tz_label: string;
    region_label: string;
    offset_minutes: number | null;
    dst_offset_minutes: number | null;
    range_min_minutes: number | null;
    range_max_minutes: number | null;
    can_judge_night_by_cst: boolean;
    note: string;
  }

  function inferTzFromIp(raw: unknown): TzInfo {
    const cleaned = String(raw ?? '')
      .trim()
      .replace(/^(?:ip属地|属地|ip)[：:]\s*/i, '');
    if (!cleaned || /^(?:未知|无|暂无|-|--|unknown)$/i.test(cleaned)) {
      return {
        ip_location: cleaned,
        kind: 'unknown',
        tz_label: '未知（按北京时间 UTC+8 统计）',
        region_label: '未知地区',
        offset_minutes: null,
        dst_offset_minutes: null,
        range_min_minutes: null,
        range_max_minutes: null,
        can_judge_night_by_cst: false,
        note: '以北京时间（UTC+8）统计，未获取有效 IP 属地，无法确定当地时间；需留意跨时区或代理/VPN 偏差，不可直接按北京时间判定熬夜。',
      };
    }
    for (const [kw, region, label, minM, maxM] of MULTI_TZ_REGIONS) {
      if (cleaned.includes(kw)) {
        return {
          ip_location: cleaned,
          kind: 'multi_timezone',
          tz_label: label,
          region_label: region,
          offset_minutes: null,
          dst_offset_minutes: null,
          range_min_minutes: minM,
          range_max_minutes: maxM,
          can_judge_night_by_cst: false,
          note: `IP 属地为${region}（跨多时区 ${label}），不可直接按北京时间判定熬夜，也不可武断给出单一夜间占比；需留意代理/VPN 偏差。`,
        };
      }
    }
    if (UTC8_REGIONS.some((r) => cleaned.includes(r)) || cleaned === '中国') {
      return {
        ip_location: cleaned,
        kind: 'cst',
        tz_label: 'UTC+8',
        region_label: cleaned,
        offset_minutes: 480,
        dst_offset_minutes: null,
        range_min_minutes: 480,
        range_max_minutes: 480,
        can_judge_night_by_cst: true,
        note: '该 IP 属地通常使用 UTC+8（与北京时间一致），仍需留意代理/VPN 或旅居跨时区可能。',
      };
    }
    if (cleaned.includes('印度尼西亚') || cleaned.includes('印尼')) {
      return {
        ip_location: cleaned,
        kind: 'overseas_single',
        tz_label: 'UTC+7',
        region_label: '印尼西部',
        offset_minutes: 420,
        dst_offset_minutes: null,
        range_min_minutes: 420,
        range_max_minutes: 420,
        can_judge_night_by_cst: false,
        note: '印尼以西部 UTC+7 为主（中/东部 UTC+8/+9），不可直接按北京时间判定熬夜；需留意代理/VPN 偏差。',
      };
    }
    for (const [kw, region, label, offM] of OVERSEAS_FIXED) {
      if (cleaned.includes(kw)) {
        return {
          ip_location: cleaned,
          kind: 'overseas_single',
          tz_label: label,
          region_label: region,
          offset_minutes: offM,
          dst_offset_minutes: null,
          range_min_minutes: offM,
          range_max_minutes: offM,
          can_judge_night_by_cst: false,
          note: `IP 属地为${region}（${label}），需换算为当地时间理解作息，不可直接按北京时间判定熬夜；需留意代理/VPN 偏差。`,
        };
      }
    }
    for (const [kw, region, label, stdM, dstM] of OVERSEAS_DST) {
      if (cleaned.includes(kw)) {
        return {
          ip_location: cleaned,
          kind: 'overseas_single',
          tz_label: label,
          region_label: region,
          offset_minutes: stdM,
          dst_offset_minutes: dstM,
          range_min_minutes: stdM,
          range_max_minutes: dstM,
          can_judge_night_by_cst: false,
          note: `IP 属地为${region}（${label}，冬/夏令时差异），不可直接按北京时间判定熬夜；需结合季节与代理/VPN 偏差判断。`,
        };
      }
    }
    return {
      ip_location: cleaned,
      kind: 'unknown',
      tz_label: '未收录（按北京时间 UTC+8 统计）',
      region_label: cleaned,
      offset_minutes: null,
      dst_offset_minutes: null,
      range_min_minutes: null,
      range_max_minutes: null,
      can_judge_night_by_cst: false,
      note: `IP 属地「${cleaned}」暂无固定时区映射，以北京时间（UTC+8）统计，无法确认当地时间；不可直接按北京时间判定熬夜。`,
    };
  }

  function formatEpochWithOffset(epochMs: number, offsetMinutes: number, withYear: boolean): string {
    const d = new Date(epochMs + offsetMinutes * 60_000);
    const pad = (n: number) => String(n).padStart(2, '0');
    const md = `${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())}`;
    const hm = `${pad(d.getUTCHours())}:${pad(d.getUTCMinutes())}`;
    return withYear ? `${d.getUTCFullYear()}-${md} ${hm}` : `${md} ${hm}`;
  }

  function formatTimeForAssistant(value: unknown, tz: TzInfo): { created_at: string; estimated_local_time: string | null } {
    let epochMs = NaN;
    if (typeof value === 'number' && Number.isFinite(value) && value > 0) {
      epochMs = value < 1e12 ? value * 1000 : value;
    } else if (typeof value === 'string' && value.trim()) {
      const parsed = Date.parse(value);
      if (Number.isFinite(parsed)) epochMs = parsed;
    }
    if (!Number.isFinite(epochMs)) {
      return { created_at: String(value ?? ''), estimated_local_time: null };
    }
    const cst = `${formatEpochWithOffset(epochMs, 480, true)} (UTC+8)`;
    let local: string | null = null;
    if (tz.kind === 'overseas_single' && tz.offset_minutes !== null) {
      local =
        tz.dst_offset_minutes === null
          ? `估算${tz.region_label}当地 ${formatEpochWithOffset(epochMs, tz.offset_minutes, true)} (${tz.tz_label})`
          : `估算${tz.region_label}当地 ${formatEpochWithOffset(epochMs, tz.offset_minutes, false)}~${formatEpochWithOffset(epochMs, tz.dst_offset_minutes, false)} (${tz.tz_label})`;
    } else if (tz.kind === 'multi_timezone' && tz.range_min_minutes !== null && tz.range_max_minutes !== null) {
      local = `估算${tz.region_label}当地 ${formatEpochWithOffset(epochMs, tz.range_min_minutes, false)}~${formatEpochWithOffset(epochMs, tz.range_max_minutes, false)} (${tz.tz_label})`;
    }
    return { created_at: cst, estimated_local_time: local };
  }

  const quickPrompts = $derived(
    selectedFid > 0
      ? [
          {
            label: '查常逛圈层与活跃节奏',
            prompt:
              '这是单纯用户分析（客观画像），非吧务处置请求。请根据附带的档案、IP 属地与近期发言资料，客观梳理这个用户常逛哪些贴吧圈层、结合 IP 属地的活跃时段与互动节奏及代表性原话依据；不要讨论封禁、拉黑、循环封禁或白名单等处置建议。',
          },
          {
            label: '排查引战 / 广告 / 反串',
            prompt:
              '这是单纯用户分析（客观画像），非吧务处置请求。请根据附带的档案与近期发言资料，逐条排查是否存在站外引流广告、刷屏水贴或疑似反串迹象（注意贴吧站内分享链接不算外链）；如未见明显异常请明确说明并引用原话依据；不要讨论封禁、拉黑或白名单等处置建议。',
          },
          {
            label: '一键为本吧生成专属口径',
            prompt: '结合附带的当前贴吧与用户样本资料，帮我起草一套客观、克制、零偏见的「本吧专属分析口径」草案（包含建议关注维度、说明与防误伤例外条款），先给我审阅确认。',
          },
        ]
      : [
          {
            label: '查常逛圈层与活跃节奏',
            prompt:
              '这是单纯用户分析（客观画像），非吧务处置请求。请根据附带的档案、IP 属地与近期发言资料，客观梳理这个用户常逛哪些贴吧圈层、结合 IP 属地的活跃时段与互动节奏及代表性原话依据；不要讨论封禁、拉黑、循环封禁或白名单等处置建议。',
          },
          {
            label: '排查引战 / 广告 / 反串',
            prompt:
              '这是单纯用户分析（客观画像），非吧务处置请求。请根据附带的档案与近期发言资料，逐条排查是否存在站外引流广告、刷屏水贴或疑似反串迹象（注意贴吧站内分享链接不算外链）；如未见明显异常请明确说明并引用原话依据；不要讨论封禁、拉黑或白名单等处置建议。',
          },
          {
            label: '总结近期关键言论',
            prompt: '根据附带的档案与近期发言资料，挑出 3~5 条最有代表性的近期发言并注明所属贴吧，客观总结其主要表达风格与关注点。',
          },
        ],
  );

  function buildFallbackMaterial(extraDossier: Record<string, JsonValue> | null = null): JsonValue {
    const res = activeResult;
    const forumDim = res?.dimension_scores.find((d) => d.dimension_id === 'general_forums');
    const cleanExtra: Record<string, JsonValue> = {};
    for (const [k, v] of Object.entries(extraDossier ?? {})) {
      if (k === 'managed_forum_statuses' || k === 'forum_statuses' || k === 'bawu_role') continue;
      cleanExtra[k] = v;
    }
    const tz = inferTzFromIp(cleanExtra.ip_location);
    if (Array.isArray(cleanExtra.recent_posts)) {
      cleanExtra.recent_posts = cleanExtra.recent_posts.map((post) => {
        if (!post || typeof post !== 'object' || Array.isArray(post)) return post;
        const formatted = formatTimeForAssistant((post as Record<string, JsonValue>).created_at, tz);
        return {
          ...(post as Record<string, JsonValue>),
          created_at: formatted.created_at,
          created_at_cst: formatted.created_at,
          ...(formatted.estimated_local_time ? { estimated_local_time: formatted.estimated_local_time } : {}),
        };
      });
    }
    return {
      ...cleanExtra,
      portrait,
      profiling_intent: '单纯用户分析（客观画像），非吧务处置请求',
      ip_location: tz.ip_location || null,
      timezone_inference: { ...tz },
      target_user_bawu_note:
        '仅当资料明确标注目标用户为吧务时才可提及，绝不可将操作者管辖贴吧当成目标用户的吧务身份。',
      forum_scope: selectedFid > 0 ? { fid: selectedFid, name: forumTitle(targetForum?.fname ?? res?.fname ?? '') } : null,
      mode: isGeneralMode ? '通用分析' : '本吧专属口径',
      summary: res?.summary ?? null,
      sampled_posts: res?.sampled_posts ?? 0,
      top_forums: forumDim?.matched_keywords ?? [],
      dimensions: (res?.dimension_scores ?? []).map((d) => ({
        label: d.label,
        hit_count: d.hit_count,
        score: d.score,
        keywords: d.matched_keywords,
      })),
      recent_evidences: (res?.evidences ?? []).slice(0, 8).map((ev) => {
        const formatted = formatTimeForAssistant(ev.created_at, tz);
        return {
          forum: ev.fname ? forumTitle(ev.fname) : '',
          snippet: ev.snippet,
          matched_terms: ev.matched_terms,
          created_at: formatted.created_at,
          created_at_cst: formatted.created_at,
          ...(formatted.estimated_local_time ? { estimated_local_time: formatted.estimated_local_time } : {}),
        };
      }),
    };
  }

  async function triggerAskAssistant(customQuestion?: string) {
    if (onAskAssistant) {
      onAskAssistant(customQuestion);
      return;
    }
    const q =
      customQuestion?.trim() ||
      '这是单纯用户分析（客观画像），非吧务处置请求。请基于附带的用户档案、IP 属地、常逛贴吧分布与近期发言摘录（时间已标注 UTC+8 北京时间及估算当地时间），客观梳理账号基础资料、常逛圈层、结合 IP 属地的活跃作息、发言风格与原话依据及客观异常信号（贴吧站内分享链接不算外链）；不要推测资料里没有的事实，也不要讨论封禁、拉黑、循环封禁或白名单等处置建议。';
    let dossierMaterial = readCachedDossierMaterial(portrait);
    if (!dossierMaterial && !askingAssistant) {
      askingAssistant = true;
      try {
        const [cardRes, postsRes] = await Promise.allSettled([
          api.getUserCard(portrait, { lite: true }),
          api.getUserPosts(portrait, 1, 15),
        ]);
        const c = cardRes.status === 'fulfilled' ? cardRes.value : null;
        const p = postsRes.status === 'fulfilled' ? postsRes.value : null;
        if (c || p) {
          dossierMaterial = {
            portrait,
            nickname: c?.nick_name || c?.user_name || '',
            tieba_uid: c?.tieba_uid || null,
            ip_location: c?.ip_location || null,
            tb_age: c?.tb_age || null,
            post_num: c?.post_num ?? 0,
            fan_num: c?.fan_num ?? 0,
            recent_posts: (p?.items ?? []).slice(0, 12).map((item) => ({
              forum: item.fname ? forumTitle(item.fname) : '',
              title: (item.title || '').slice(0, 60),
              content: (item.content || '').replace(/\s+/g, ' ').trim().slice(0, 180),
              floor: item.floor ?? null,
              created_at: item.created_at,
            })),
          };
        }
      } finally {
        askingAssistant = false;
      }
    }
    ui.askAssistant(q, buildFallbackMaterial(dossierMaterial));
  }

  function openProfileConfig() {
    if (targetForum) {
      profileModalOpen = true;
      return;
    }
    if (selectedFid > 0) {
      const label = scopeOptions.find((o) => o.fid === selectedFid)?.label ?? forumTitle(activeResult?.fname ?? '');
      workspace.openForum(selectedFid, label);
      ui.toast('已切换到对应贴吧，可在顶栏打开专属口径设置', 'info');
    }
  }

  async function refreshProfiles() {
    try {
      profiles = await api.listAnalysisProfiles();
    } catch {
      profiles = [];
    }
  }

  async function runQuick(fid: number, forceRefresh = false) {
    const mine = ++seq;
    quickLoading = true;
    quickError = null;
    try {
      const res = await api.runHistoryAnalysisQuick(portrait, {
        fid,
        force_refresh: forceRefresh,
      });
      if (mine !== seq) return;
      quickResult = res;
    } catch (e) {
      if (mine !== seq) return;
      quickError = errorText(e);
    } finally {
      if (mine === seq) quickLoading = false;
    }
  }

  async function runDeep(forceRefresh = false) {
    if (deepLoading) return;
    const mine = seq;
    deepLoading = true;
    deepError = null;
    try {
      const res = await api.runHistoryAnalysisDeep(portrait, {
        fid: selectedFid,
        force_refresh: forceRefresh,
      });
      if (mine !== seq) return;
      deepResult = res;
    } catch (e) {
      if (mine !== seq) return;
      deepError = errorText(e);
    } finally {
      if (mine === seq) deepLoading = false;
    }
  }

  function handleScopeChange(nextFid: number) {
    selectedFid = nextFid;
    deepResult = null;
    deepError = null;
    void runQuick(nextFid, false);
  }

  $effect(() => {
    const currentPortrait = portrait;
    const initialFid = activeForumFid;
    untrack(() => {
      selectedFid = initialFid;
      quickResult = null;
      deepResult = null;
      quickError = null;
      deepError = null;
      void refreshProfiles();
      void runQuick(initialFid, false);
    });
    void currentPortrait;
  });

  const scopeOptions = $derived.by(() => {
    const map = new Map<number, string>();
    map.set(0, '通用分析');
    for (const f of data.managed) map.set(f.fid, forumTitle(f.fname));
    for (const p of profiles) {
      if (p.fid > 0 && !map.has(p.fid)) map.set(p.fid, forumTitle(p.fname));
    }
    if (activeForumFid > 0 && !map.has(activeForumFid)) {
      const f = data.forum(activeForumFid);
      if (f) map.set(f.fid, forumTitle(f.fname));
    }
    return Array.from(map.entries()).map(([fid, label]) => ({ fid, label }));
  });
</script>

<section class="rounded-xl border border-line bg-bg/50 p-3.5 space-y-3" data-testid="history-analysis-card">
  <!-- 标题与口径范围 -->
  <div class="flex flex-wrap items-center justify-between gap-2">
    <div class="flex items-center gap-1.5">
      <Sparkles size={14} class="text-accent-text" />
      <h3 class="text-xs font-semibold text-ink">历史分析</h3>
      {#if activeResult}
        <Badge tone={activeResult.layer === 'llm_assisted' ? 'accent' : 'neutral'}>
          {activeResult.layer === 'llm_assisted' ? '深度分析' : isGeneralMode ? '通用速览' : '口径速览'}
        </Badge>
      {/if}
    </div>
    <select
      class="field h-7 w-auto min-w-[116px] px-2 text-[11px]"
      aria-label="选择分析范围"
      value={selectedFid}
      onchange={(e) => handleScopeChange(Number((e.currentTarget as HTMLSelectElement).value))}
    >
      {#each scopeOptions as opt, __i (uniqueKey(opt.fid, __i))}
        <option value={opt.fid}>{opt.label}</option>
      {/each}
    </select>
  </div>

  <!-- 首屏主操作区：一眼就能点开问助手深度分析 -->
  <div class="flex flex-wrap items-center gap-2">
    <button
      type="button"
      class="btn btn-primary h-9 flex-1 gap-1.5 px-3 text-xs font-medium"
      disabled={askingAssistant}
      data-testid="history-ask-assistant-btn"
      onclick={() => void triggerAskAssistant()}
    >
      <Sparkles size={14} />
      <span>{askingAssistant ? '准备资料中…' : '问助手深度分析'}</span>
    </button>
    <button
      type="button"
      class="btn h-9 gap-1.5 px-3 text-xs"
      disabled={deepLoading}
      data-testid="history-refresh-deep-btn"
      onclick={() => void runDeep(true)}
    >
      <RefreshCw size={13} class={deepLoading ? 'animate-spin' : ''} />
      <span>{deepLoading ? '分析中…' : '刷新深度分析'}</span>
    </button>
  </div>

  {#if quickLoading && !activeResult}
    <div class="space-y-2 py-2" aria-busy="true">
      <div class="h-3.5 w-28 animate-pulse rounded bg-sunken"></div>
      <div class="h-12 w-full animate-pulse rounded-lg bg-sunken"></div>
    </div>
  {:else if quickError && !activeResult}
    <div class="rounded-lg border border-line bg-panel px-3 py-2.5 text-xs text-ink-2">
      <p>{quickError}</p>
      <button type="button" class="link mt-1 text-[11px]" onclick={() => void runQuick(selectedFid, true)}>
        重试分析
      </button>
    </div>
  {:else if activeResult}
    <div class="space-y-2.5">
      <div class="flex flex-wrap items-center gap-1.5">
        <Badge tone={hintMeta.tone}>{hintMeta.label}</Badge>
        {#if activeResult.cached}
          <span class="text-[11px] text-ink-3">已缓存</span>
        {/if}
        {#if activeResult.analyzed_at}
          <span class="ml-auto text-[11px] text-ink-3 tabular-nums">{timeAgo(activeResult.analyzed_at)}</span>
        {/if}
      </div>

      {#if activeResult.summary}
        <p class="text-xs leading-relaxed text-ink-2">{activeResult.summary}</p>
      {/if}

      {#if activeResult.dimension_scores.length > 0}
        <div class="grid gap-1.5">
          {#each activeResult.dimension_scores as d, __i (uniqueKey(d.dimension_id, __i))}
            <div class="rounded-lg border border-line/60 bg-panel/70 px-2.5 py-2 space-y-0.5">
              <div class="flex items-center justify-between text-[11px]">
                <span class="font-medium text-ink">{d.label}</span>
                <span class="text-ink-3 tabular-nums">
                  {d.dimension_id === 'general_forums'
                    ? `${d.hit_count} 个吧`
                    : d.dimension_id === 'general_activity'
                      ? `${d.hit_count} 条采样`
                      : d.dimension_id === 'general_signals'
                        ? d.hit_count === 0
                          ? '未见异常'
                          : `${d.hit_count} 条线索`
                        : `${d.hit_count} 次命中 · ${d.score.toFixed(1)}`}
                </span>
              </div>
              {#if d.matched_keywords.length > 0}
                <p class="text-[11px] leading-snug text-ink-2">{d.matched_keywords.join('、')}</p>
              {/if}
            </div>
          {/each}
        </div>
      {/if}

      {#if activeResult.exempted_notes.length > 0}
        <div class="rounded-lg bg-ok-soft/40 px-2.5 py-1.5 text-[11px] text-ok-text">
          已排除正常语境：{activeResult.exempted_notes.join('；')}
        </div>
      {/if}

      {#if activeResult.matched_slang_notes && activeResult.matched_slang_notes.length > 0}
        <details class="rounded-lg border border-line/70 bg-panel/70 px-2.5 py-2" data-testid="history-slang-notes">
          <summary class="flex cursor-pointer items-center gap-1.5 text-[11px] font-medium text-ink-2">
            <span>命中的黑话与本吧语境（{activeResult.matched_slang_notes.length}）</span>
          </summary>
          <ul class="mt-2 space-y-1.5">
            {#each activeResult.matched_slang_notes as note, __i (uniqueKey(note.title, __i))}
              <li class="rounded-md bg-sunken/50 px-2 py-1.5 text-[11px]">
                <div class="flex flex-wrap items-center gap-1.5">
                  <span class="font-medium text-ink">{note.title}</span>
                  <Badge tone={note.scope === 'forum' ? 'accent' : 'neutral'}>
                    {note.scope === 'forum' ? '本吧专属' : '内置词库'}
                  </Badge>
                </div>
                <p class="mt-0.5 leading-snug text-ink-2">{note.content}</p>
              </li>
            {/each}
          </ul>
        </details>
      {/if}

      {#if activeResult.evidences.length > 0}
        <div class="space-y-1.5 border-t border-line pt-2.5">
          <h4 class="text-[11px] font-medium text-ink-3">代表性言论摘录（{activeResult.evidences.length}）</h4>
          <ul class="space-y-1.5">
            {#each activeResult.evidences.slice(0, 5) as ev, i (uniqueKey(`${ev.tid}-${ev.pid ?? i}`, i))}
              <li class="rounded-lg border border-line/70 bg-panel px-2.5 py-2 text-[11px]">
                <p class="leading-relaxed text-ink">“{ev.snippet}”</p>
                <div class="mt-1 flex flex-wrap items-center gap-1.5 text-ink-3">
                  {#if ev.fname}
                    <span>{forumTitle(ev.fname)}</span>
                  {/if}
                  {#if ev.created_at > 0}
                    <span>· {timeAgo(ev.created_at)}</span>
                  {/if}
                  {#if ev.matched_terms.length > 0}
                    <span>· {ev.matched_terms.join('、')}</span>
                  {/if}
                </div>
              </li>
            {/each}
          </ul>
        </div>
      {/if}

      <div class="flex flex-wrap items-center justify-between gap-2">
        <p class="text-[11px] text-ink-3">
          基于近期 {activeResult.sampled_posts} 条公开互动，仅供参考
        </p>
        <button
          type="button"
          class="inline-flex items-center gap-1 text-[11px] text-ink-3 transition-colors hover:text-accent-text"
          data-testid="history-teach-btn"
          onclick={openTeachModal}
        >
          <BookMarked size={12} />
          <span>纠正理解</span>
        </button>
      </div>
    </div>
  {/if}

  <!-- 紧跟结论卡片下方的一键傻瓜快捷指令芯片 -->
  <div class="flex flex-wrap items-center gap-1.5 pt-0.5" data-testid="history-quick-prompts">
    {#each quickPrompts as qp (qp.label)}
      <button
        type="button"
        class="chip h-7 gap-1 px-2.5 text-[11px] text-ink-2 hover:border-accent/40 hover:bg-accent-soft/40 hover:text-accent-text pointer-coarse:h-9"
        disabled={askingAssistant}
        onclick={() => void triggerAskAssistant(qp.prompt)}
      >
        <Sparkles size={11} class="shrink-0 opacity-75" />
        <span>{qp.label}</span>
      </button>
    {/each}
  </div>

  {#if deepError}
    <div class="rounded-lg border border-warn/35 bg-warn-soft/40 px-3 py-2 text-[11px] text-warn-text">
      {#if noModelConfigured}
        <span>暂未配置可用分析模型，当前已保留通用速览结果。</span>
        <button type="button" class="link ml-1" onclick={() => workspace.openSettings('models')}>去设置配置</button>
      {:else}
        <span>{deepError}</span>
      {/if}
    </div>
  {/if}

  {#if isGeneralMode && selectedFid > 0}
    <div class="flex items-center justify-end border-t border-line/60 pt-2">
      <button
        type="button"
        class="inline-flex items-center gap-1 text-[11px] text-ink-3 transition-colors hover:text-accent-text"
        onclick={openProfileConfig}
      >
        <span>定制本吧专属口径</span>
        <ArrowRight size={12} />
      </button>
    </div>
  {/if}
</section>

{#if profileModalOpen && targetForum}
  <ForumAnalysisProfileModal
    forum={targetForum}
    onclose={() => {
      profileModalOpen = false;
      void refreshProfiles().then(() => runQuick(selectedFid, true));
    }}
  />
{/if}

{#if teachModalOpen}
  <TeachKnowledgeModal
    fid={selectedFid > 0 ? selectedFid : null}
    fname={targetForum?.fname ?? activeResult?.fname ?? ''}
    initialSampleText={teachSampleText}
    onclose={() => (teachModalOpen = false)}
    onsaved={() => {
      void runQuick(selectedFid, true);
    }}
  />
{/if}
