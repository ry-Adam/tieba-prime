<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { ui } from '$lib/stores/ui.svelte';
  import type { RulePreset } from '$lib/types';
  import { forumTitle, percent } from '$lib/utils/format';
  import { displayModes, moderationAction, notifyEvent } from '$lib/utils/labels';
  import { regexProblem } from '$lib/utils/pattern';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Upload from 'lucide-svelte/icons/upload';
  import Field from '../ui/Field.svelte';
  import ListInput from '../ui/ListInput.svelte';
  import Switch from '../ui/Switch.svelte';
  import BulkKeywordsModal from './BulkKeywordsModal.svelte';
  import PatternInput from './PatternInput.svelte';
  import StepList from './StepList.svelte';

  let { draft = $bindable() }: { draft: RulePreset } = $props();
  let bulkOpen = $state(false);
  let descEl = $state<HTMLTextAreaElement>();
  const supportsFieldSizing =
    typeof CSS !== 'undefined' && typeof CSS.supports === 'function' && CSS.supports('field-sizing', 'content');

  function syncDescHeight(el: HTMLTextAreaElement | undefined = descEl) {
    if (!el || supportsFieldSizing) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
  }

  $effect(() => {
    void draft.description;
    syncDescHeight(descEl);
  });
  const patrol = $derived(draft.scope === 'forum_patrol');
  const forums = $derived(patrol ? data.managed : data.forums.value);
  const blocks = $derived(['delete_and_block', 'block_only', 'add_loop_ban'].includes(draft.action.moderation_action));

  const CONTENT_TYPES = [
    { value: 'thread', label: '主题帖' },
    { value: 'post', label: '楼层' },
    { value: 'comment', label: '楼中楼' },
  ];
  const TONES = [
    { value: 'neutral', label: '灰' },
    { value: 'info', label: '蓝' },
    { value: 'success', label: '绿' },
    { value: 'warn', label: '橙' },
    { value: 'danger', label: '红' },
  ];
  const SENSITIVITY_PRESETS = [
    {
      id: 'conservative',
      label: '稳妥',
      auto: 0.92,
      review: 0.65,
      max10m: 5,
      hint: '高把握才自动处置，优先送待审，每 10 分钟最多 5 次',
    },
    {
      id: 'balanced',
      label: '均衡',
      auto: 0.85,
      review: 0.55,
      max10m: 10,
      hint: '兼顾效率与误伤控制，每 10 分钟最多 10 次',
    },
    {
      id: 'strict',
      label: '严格',
      auto: 0.75,
      review: 0.4,
      max10m: 20,
      hint: '更积极拦截疑似违规，建议先配合演练模式观察，每 10 分钟最多 20 次',
    },
  ] as const;

  const activeTier = $derived(
    SENSITIVITY_PRESETS.find(
      (t) =>
        Math.abs(draft.auto_execute_confidence - t.auto) < 0.005 &&
        Math.abs(draft.review_confidence - t.review) < 0.005 &&
        (!patrol || draft.max_actions_per_10min === t.max10m),
    ) ?? null,
  );

  function applyTier(tier: (typeof SENSITIVITY_PRESETS)[number]) {
    draft.auto_execute_confidence = tier.auto;
    draft.review_confidence = tier.review;
    draft.max_actions_per_10min = tier.max10m;
  }

  const toggle = <T,>(list: T[], value: T): T[] => (list.includes(value) ? list.filter((v) => v !== value) : [...list, value]);
  const triState = (value: boolean | null) => (value === null ? '' : value ? 'yes' : 'no');
  const fromTri = (value: string) => (value === '' ? null : value === 'yes');
</script>

{#snippet block(title: string)}
  <div class="mb-3"><h3 class="font-medium">{title}</h3></div>
{/snippet}

<div class="flex flex-col gap-8">
  <section class="grid gap-3 @lg:grid-cols-2">
    <Field label="方案名称"><input class="field" bind:value={draft.name} maxlength="40" /></Field>
    <Field label="说明"><textarea bind:this={descEl} oninput={(e) => syncDescHeight(e.currentTarget)} class="field field-sizing-content min-h-8 resize-none py-1.5! pointer-coarse:min-h-10" rows="1" bind:value={draft.description} placeholder="选填，写清楚这个方案管什么"></textarea></Field>
    <div class="@lg:col-span-2">
      <Field label="适用贴吧" hint={patrol && !draft.forum_fids.length ? '对所有开启了巡检的贴吧生效' : undefined} group>
        <div class="flex flex-wrap gap-1.5">
          <button type="button" class="chip" aria-pressed={!draft.forum_fids.length} onclick={() => (draft.forum_fids = [])}>全部贴吧</button>
          {#each forums as forum, __i (uniqueKey(forum.fid, __i))}
            <button type="button" class="chip" aria-pressed={draft.forum_fids.includes(forum.fid)} onclick={() => (draft.forum_fids = toggle(draft.forum_fids, forum.fid))}>{forumTitle(forum.fname)}</button>
          {/each}
        </div>
      </Field>
    </div>
  </section>

  <section>
    {@render block('快速筛选')}
    <div class="grid gap-3 @lg:grid-cols-2">
      <div class="flex flex-col gap-1.5">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <span class="text-xs font-medium text-ink-2">包含任一关键词</span>
          <button type="button" class="btn btn-quiet h-7 gap-1 px-2 text-xs text-ink-2" onclick={() => (bulkOpen = true)}>
            <Upload size={12} />批量导入关键词
          </button>
        </div>
        <ListInput bind:values={draft.quick_condition.keywords} label="关键词" />
      </div>
      <Field label="发帖人 IP 属地" group><ListInput bind:values={draft.quick_condition.ip_locations} label="IP 属地" placeholder="不限" /></Field>
      <Field label="发帖人带有标签" group><ListInput bind:values={draft.quick_condition.user_tags} label="用户标签" placeholder="你在档案里加的标签" /></Field>
      <Field label="发帖人等级" group>
        <div class="flex items-center gap-2">
          <input class="field" type="number" min="1" max="18" bind:value={draft.quick_condition.min_author_level} placeholder="不限" aria-label="最低等级" />
          <span class="text-ink-3">到</span>
          <input class="field" type="number" min="1" max="18" bind:value={draft.quick_condition.max_author_level} placeholder="不限" aria-label="最高等级" />
        </div>
      </Field>
      <Field label="检查范围" group>
        <div class="flex flex-wrap gap-1.5">
          {#each CONTENT_TYPES as type (type.value)}
            <button type="button" class="chip" aria-pressed={draft.quick_condition.content_types.includes(type.value)} onclick={() => (draft.quick_condition.content_types = toggle(draft.quick_condition.content_types, type.value))}>{type.label}</button>
          {/each}
        </div>
      </Field>
      {#each [{ key: 'has_images', label: '图片' }, { key: 'has_external_links', label: '站外链接' }] as const as item (item.key)}
        <Field label={item.label}>
          <Select
            class="w-full"
            title={item.label}
            value={triState(draft.quick_condition[item.key])}
            options={[{ value: '', label: '不限' }, { value: 'yes', label: '必须有' }, { value: 'no', label: '必须没有' }]}
            onchange={(v) => (draft.quick_condition[item.key] = fromTri(String(v)))}
          />
        </Field>
      {/each}
      <Field label="防挖坟（默认豁免置顶与精品）" group>
        <div class="flex flex-wrap items-center gap-2 text-xs text-ink-2">
          <span>帖龄满</span>
          <input
            class="field w-18 tabular-nums"
            type="number"
            min="1"
            max="3650"
            bind:value={draft.quick_condition.min_thread_age_days}
            placeholder="天数"
            aria-label="防挖坟帖龄天数"
          />
          <span>天且静默满</span>
          <input
            class="field w-18 tabular-nums"
            type="number"
            min="1"
            max="3650"
            bind:value={draft.quick_condition.min_inactive_days}
            placeholder="天数"
            aria-label="防挖坟静默天数"
          />
          <span>天</span>
        </div>
      </Field>
      <Field label="连楼刷屏" group>
        <div class="flex flex-wrap items-center gap-2 text-xs text-ink-2">
          <input
            class="field w-18 tabular-nums"
            type="number"
            min="1"
            max="3600"
            bind:value={draft.quick_condition.flood_window_secs}
            placeholder="秒数"
            aria-label="连楼统计时间窗口秒数"
          />
          <span>秒内连续回复超过</span>
          <input
            class="field w-18 tabular-nums"
            type="number"
            min="2"
            max="100"
            bind:value={draft.quick_condition.flood_max_replies}
            placeholder="次数"
            aria-label="连楼次数上限"
          />
          <span>次</span>
        </div>
      </Field>
    </div>
    <div class="mt-3 rounded-xl border border-line p-3.5">
      <div class="flex items-center justify-between gap-4">
        <div class="min-w-0 flex-1">
          <div class="text-sm font-medium text-ink">图片二维码引流检测</div>
        </div>
        <Switch bind:checked={draft.quick_condition.detect_qr_code} label="图片二维码引流检测" />
      </div>
      {#if draft.quick_condition.detect_qr_code}
        <div class="mt-3">
          <ListInput bind:values={draft.quick_condition.qr_content_patterns} label="二维码关键词" placeholder="例如：加群、微信、扫码" />
        </div>
      {/if}
    </div>
    <details class="group mt-4 rounded-xl border border-line" open={draft.quick_condition.regex_patterns.length > 0 && draft.quick_condition.regex_patterns.some((p) => regexProblem(p) !== null)}>
      <summary class="flex min-h-10 flex-wrap items-center gap-2 px-3.5 text-sm hover:bg-hover">
        <ChevronRight size={14} class="text-ink-3 transition-transform group-open:rotate-90" />高级匹配
        <span class="ml-auto text-xs text-ink-3">{draft.quick_condition.regex_patterns.length ? `${draft.quick_condition.regex_patterns.length} 条文字规律` : '按文字规律识别，例如联系方式'}</span>
      </summary>
      <div class="border-t border-line p-3.5"><PatternInput bind:values={draft.quick_condition.regex_patterns} /></div>
    </details>
  </section>

  <section>
    <div class="flex items-start justify-between gap-4">
      {@render block('智能判断')}
      <Switch bind:checked={draft.use_ai_review} label="智能判断" />
    </div>
    {#if draft.use_ai_review}
      <div class="mb-4 space-y-3">
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="space-y-0.5">
            <span class="text-sm font-medium text-ink">灵敏度档位</span>
            <p class="text-xs text-ink-3">
              {activeTier ? activeTier.hint : '当前为自定义参数，点选档位可一键重置'}
            </p>
          </div>
          <div
            data-testid="sensitivity-presets"
            role="radiogroup"
            aria-label="灵敏度档位"
            class="inline-flex rounded-lg border border-line bg-sunken p-0.5"
          >
            {#each SENSITIVITY_PRESETS as tier (tier.id)}
              {const checked = $derived(activeTier?.id === tier.id)}
              <button
                type="button"
                role="radio"
                aria-checked={checked}
                data-testid="sensitivity-opt-{tier.id}"
                class="h-7 rounded-md px-3 text-xs font-medium transition-colors {checked
                  ? 'bg-panel text-ink shadow-sm'
                  : 'text-ink-2 hover:text-ink'}"
                onclick={() => applyTier(tier)}
              >
                {tier.label}
              </button>
            {/each}
          </div>
        </div>

        <details class="group rounded-xl border border-line">
          <summary class="flex min-h-9 cursor-pointer flex-wrap items-center gap-2 px-3 text-xs text-ink-2 hover:bg-hover">
            <ChevronRight size={13} class="text-ink-3 transition-transform group-open:rotate-90" />
            展开高级参数
            <span class="ml-auto text-ink-3 tabular-nums">
              自动 {percent(draft.auto_execute_confidence)} · 待审 {percent(draft.review_confidence)}
            </span>
          </summary>
          <div class="grid gap-3 border-t border-line p-3 @lg:grid-cols-3">
            <Field label="使用的模型">
              <Select
                class="w-full"
                title="使用的模型"
                bind:value={draft.model_role}
                options={[{ value: 'fast', label: '快速初筛' }, { value: 'deep', label: '深度判断' }, { value: 'vision', label: '看图判断' }]}
              />
            </Field>
            <Field label="直接处置：把握不低于 {percent(draft.auto_execute_confidence)}">
              <input class="mt-1.5 w-full" type="range" min="0.5" max="1" step="0.01" bind:value={draft.auto_execute_confidence} oninput={() => (draft.review_confidence = Math.min(draft.review_confidence, draft.auto_execute_confidence))} />
            </Field>
            <Field label="送去待审：把握不低于 {percent(draft.review_confidence)}">
              <input class="mt-1.5 w-full" type="range" min="0" max="1" step="0.01" bind:value={draft.review_confidence} oninput={() => (draft.auto_execute_confidence = Math.max(draft.review_confidence, draft.auto_execute_confidence))} />
            </Field>
          </div>
        </details>
      </div>
      <h4 class="mb-2 text-sm text-ink-2">判定步骤</h4>
      <StepList bind:steps={draft.steps} />
    {/if}
  </section>

  <section>
    {@render block('命中之后')}
    <div class="grid gap-3 @lg:grid-cols-2">
      <Field label="逛贴时的显示">
        <Select
          class="w-full"
          title="逛贴时的显示"
          value={draft.action.display_mode ?? ''}
          options={[{ value: '', label: '不改变' }, ...Object.entries(displayModes).map(([value, label]) => ({ value, label }))]}
          onchange={(v) => (draft.action.display_mode = String(v) || null)}
        />
      </Field>
      <Field label="小标签" group>
        <div class="flex gap-2">
          <input class="field" value={draft.action.badge_label ?? ''} oninput={(e) => (draft.action.badge_label = e.currentTarget.value || null)} placeholder="不显示" maxlength="12" aria-label="小标签文字" />
          <Select
            class="w-24! shrink-0"
            ariaLabel="小标签颜色"
            title="小标签颜色"
            value={draft.action.badge_tone ?? 'neutral'}
            options={TONES}
            onchange={(v) => (draft.action.badge_tone = String(v))}
          />
        </div>
      </Field>
      {#if patrol}
        <Field label="吧务处置">
          <Select
            class="w-full"
            title="吧务处置"
            bind:value={draft.action.moderation_action}
            options={Object.entries(moderationAction).map(([value, label]) => ({ value, label }))}
            onchange={() => (draft.action.block_days = blocks ? (draft.action.block_days ?? 1) : null)}
          />
        </Field>
        {#if blocks}<Field label="封禁天数"><input class="field" type="number" min="1" max="90" bind:value={draft.action.block_days} /></Field>{/if}
        <Field label="理由模板"><input class="field" bind:value={draft.action.reason_template} placeholder="例如：违反吧规，发布广告" /></Field>
        <Field label="10 分钟内最多处置" tip="超过后自动刹车并提醒你" tipVariant="warn"><input class="field" type="number" min="1" value={draft.max_actions_per_10min} oninput={(e) => (draft.max_actions_per_10min = Number(e.currentTarget.value) || 1)} /></Field>
        <label class="flex items-center gap-2.5 text-sm @lg:col-span-2"><input type="checkbox" bind:checked={draft.action.cascade_thread_if_op} />违规的人是楼主时，删除整帖</label>
      {/if}
      <Field label="提醒我">
        <Select
          class="w-full"
          title="提醒事件"
          value={draft.action.notify_event ?? ''}
          options={[
            { value: '', label: '不提醒' },
            ...(['interest_radar_hit', 'review_pending', 'auto_moderation_executed'] as const).map((event) => ({
              value: event,
              label: notifyEvent[event],
            })),
          ]}
          onchange={(v) => (draft.action.notify_event = String(v) || null)}
        />
      </Field>
    </div>
  </section>
</div>
{#if bulkOpen}
  <BulkKeywordsModal
    existing={draft.quick_condition.keywords}
    onimport={(added) => {
      draft.quick_condition.keywords = [...draft.quick_condition.keywords, ...added];
      ui.toast(`已填入 ${added.length} 条关键词，记得点击保存`, 'success');
    }}
    onclose={() => (bulkOpen = false)}
  />
{/if}
