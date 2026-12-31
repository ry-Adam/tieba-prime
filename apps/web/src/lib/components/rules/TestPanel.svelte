<script lang="ts">
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Play from 'lucide-svelte/icons/play';
  import { api, errorText } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import type { RulePreset, RuleTestResult } from '$lib/types';
  import { forumTitle, percent } from '$lib/utils/format';
  import { actionText } from '$lib/utils/labels';
  import Badge from '../ui/Badge.svelte';
  import Field from '../ui/Field.svelte';

  let { preset }: { preset: RulePreset | null } = $props();
  let runModel = $state(true);
  let busy = $state(false);
  let error = $state<string | null>(null);
  let result = $state<RuleTestResult | null>(null);
  let panel: HTMLElement;

  const sample = $derived(data.sample);
  const hasEnabledModel = $derived(data.providers.value.some((p) => p.enabled && p.base_url.trim() && p.model_name.trim()));
  const ROLE: Record<string, string> = { system: '规则说明', user: '内容', assistant: '示范回答' };

  $effect(() => {
    if (!data.sampleSeq) return;
    untrack(() => {
      result = null;
      error = null;
      panel.scrollIntoView({ block: 'nearest' });
    });
  });

  async function run(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !sample.content.trim()) return;
    busy = true;
    error = null;
    try {
      const normalizedForum = sample.forum.replace(/吧$/, '').trim();
      const matchedForum = normalizedForum
        ? data.forums.value.find((f) => f.fname.replace(/吧$/, '').trim() === normalizedForum)
        : null;
      result = await api.testRule({
        // 直接用编辑中的内容试跑，不用先保存
        preset_id: preset?.id ?? null,
        preset_override: preset ? $state.snapshot(preset) : null,
        fid: matchedForum?.fid ?? null,
        forum_name: normalizedForum,
        thread_title: sample.title,
        parent_content: sample.parent || null,
        content: sample.content,
        author_name: sample.author,
        author_level: sample.level ?? 1,
        author_ip: sample.ip,
        run_model: runModel,
      });
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<section bind:this={panel} class="scroll-mt-4" aria-label="规则试跑与效果预览">
  <div class="mb-2 flex items-baseline justify-between gap-2">
    <h2 class="text-xs font-semibold text-ink">规则试跑</h2>
    <p class="truncate text-[11px] text-ink-3">方案：{preset?.name ?? '默认规则'}</p>
  </div>
  <form class="flex flex-col gap-2" onsubmit={run}>
    <textarea class="field px-2.5 py-1.5 text-xs" rows="3" bind:value={data.sample.content} placeholder="贴入一段发言" aria-label="待试跑的内容"></textarea>
    <input class="field h-7 px-2 text-xs" bind:value={data.sample.title} placeholder="帖子标题（选填）" aria-label="帖子标题" />
    <details class="group">
      <summary class="flex h-7 items-center gap-1 text-xs text-ink-3 hover:text-ink"><ChevronRight size={12} class="transition-transform group-open:rotate-90" />更多背景</summary>
      <div class="mt-2 grid grid-cols-2 gap-2">
        <Field label="所在贴吧">
          <input class="field h-7 px-2 text-xs" list="tp-forums" bind:value={data.sample.forum} />
          <datalist id="tp-forums">{#each data.forums.value as forum, __i (uniqueKey(forum.fid, __i))}<option value={forumTitle(forum.fname)}></option>{/each}</datalist>
        </Field>
        <Field label="发帖人"><input class="field h-7 px-2 text-xs" bind:value={data.sample.author} /></Field>
        <Field label="等级"><input class="field h-7 px-2 text-xs" type="number" min="1" max="18" bind:value={data.sample.level} /></Field>
        <Field label="IP 属地"><input class="field h-7 px-2 text-xs" bind:value={data.sample.ip} /></Field>
        <div class="col-span-2"><Field label="回复的是哪段话"><textarea class="field px-2 py-1 text-xs" rows="2" bind:value={data.sample.parent}></textarea></Field></div>
      </div>
    </details>
    <div class="flex items-center gap-2">
      <label class="flex h-7 flex-1 items-center gap-1.5 text-xs text-ink-2">
        <input type="checkbox" bind:checked={runModel} disabled={data.providers.loaded && !hasEnabledModel} />
        让模型真的判断一次
      </label>
      <button class="btn btn-primary h-7 px-2.5 text-xs" disabled={busy || !sample.content.trim()}><Play size={12} />{busy ? '试跑中…' : '试跑'}</button>
    </div>
    {#if data.providers.loaded && !hasEnabledModel && runModel}
      <p class="rounded-lg border border-warn/30 bg-warn-soft/50 px-2.5 py-1.5 text-[11px] leading-relaxed text-warn-text">
        尚未配置可用模型接口。请先到「设置 › 模型提供商」添加模型，或取消勾选以仅测试关键词规则。
      </p>
    {/if}
  </form>
  {#if error}<p class="mt-2 rounded-lg bg-danger-soft px-2.5 py-1.5 text-xs text-danger-text" role="alert">{error}</p>{/if}

  {#if result}
    <div class="mt-3.5 border-t border-line pt-3 transition-opacity {busy ? 'opacity-50' : ''}" role="status">
      <div class="flex flex-wrap items-baseline gap-2">
        <span class="text-sm font-semibold">{actionText(result.final_action)}</span>
        <span class="ml-auto text-[11px] text-ink-3 tabular-nums">用时 {(result.elapsed_ms / 1000).toFixed(1)} 秒</span>
      </div>
      {#if result.verdict}
        {const verdict = $derived(result.verdict)}
        <div class="mt-1.5 flex items-center gap-1.5"><Badge tone={verdict.violated ? 'danger' : 'success'}>{verdict.violated ? verdict.category || '违规' : '不违规'}</Badge><span class="text-xs text-ink-2 tabular-nums">把握 {percent(verdict.confidence)}</span></div>
        <p class="read mt-1.5 text-xs">{verdict.reason}</p>
        {#if verdict.thinking}
          <details class="mt-1.5 text-xs text-ink-3"><summary class="hover:text-ink">思考过程</summary><p class="read mt-1 border-l-2 border-line pl-2.5">{verdict.thinking}</p></details>
        {/if}
      {:else if runModel && preset?.use_ai_review}<p class="mt-1 text-xs text-ink-3">没有经过模型判断</p>{/if}

      <dl class="mt-4 flex flex-col gap-3 text-sm">
        <div class="flex gap-3"><dt class="w-16 shrink-0 text-ink-3">快速筛选</dt><dd>{result.quick_filter_matched ? '命中' : '没有命中'}</dd></div>
        <div class="flex gap-3"><dt class="w-16 shrink-0 text-ink-3">命中吧规</dt><dd class="flex min-w-0 flex-wrap gap-1">{#each result.matched_lore_titles as title, __i (uniqueKey(title, __i))}<Badge tone="info">{title}</Badge>{:else}没有{/each}</dd></div>
        <div class="flex gap-3"><dt class="w-16 shrink-0 text-ink-3">清洗后</dt><dd class="read min-w-0">{result.cleaned_content}</dd></div>
      </dl>

      {#if result.prompt_blocks.length}
        <h3 class="mt-5 mb-2 flex flex-wrap gap-2 text-sm text-ink-2">模型看到的完整内容<span class="ml-auto text-xs text-ink-3 tabular-nums">约 {result.total_estimated_tokens} 用量</span></h3>
        <div class="overflow-hidden rounded-xl border border-line">
          {#each result.prompt_blocks as block, i (i)}
            <details class="group border-b border-line last:border-0">
              <summary class="flex items-center gap-2 px-3 py-2 text-sm hover:bg-hover">
                <ChevronRight size={13} class="shrink-0 text-ink-3 transition-transform group-open:rotate-90" />
                <span class="min-w-0 flex-1 truncate">{block.name}</span>
                <span class="shrink-0 text-xs text-ink-3 tabular-nums">{ROLE[block.role] ?? '内容'} · {block.estimated_tokens}</span>
              </summary>
              <pre class="read bg-sunken px-3 py-2.5 font-sans text-xs leading-relaxed text-ink-2">{block.content}</pre>
            </details>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
</section>
