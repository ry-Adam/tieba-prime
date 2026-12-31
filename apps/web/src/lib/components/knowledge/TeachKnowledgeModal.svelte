<script lang="ts">
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { api, errorText } from '$lib/api';
  import Badge from '$lib/components/ui/Badge.svelte';
  import Field from '$lib/components/ui/Field.svelte';
  import ListInput from '$lib/components/ui/ListInput.svelte';
  import Modal from '$lib/components/ui/Modal.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { LoreEntry, LoreScope } from '$lib/types';
  import { forumTitle, newId } from '$lib/utils/format';

  let {
    fid = null,
    fname = '',
    initialInstruction = '',
    initialSampleText = '',
    onclose,
    onsaved,
  }: {
    fid?: number | null;
    fname?: string;
    initialInstruction?: string;
    initialSampleText?: string;
    onclose: () => void;
    onsaved?: (saved: LoreEntry[], updatedSummary?: string | null) => void;
  } = $props();

  const hasForum = $derived(typeof fid === 'number' && fid > 0);
  // svelte-ignore state_referenced_locally
  let scope = $state<LoreScope>(typeof fid === 'number' && fid > 0 ? 'forum' : 'global');
  // svelte-ignore state_referenced_locally
  let instruction = $state(initialInstruction);
  // svelte-ignore state_referenced_locally
  let sampleText = $state(initialSampleText);
  let generating = $state(false);
  let saving = $state(false);
  let error = $state<string | null>(null);
  let warnings = $state<string[]>([]);
  let usedLlm = $state(false);
  let drafts = $state<LoreEntry[]>([]);
  let summarySuggestion = $state('');
  let applySummary = $state(true);

  const effectiveFid = $derived(scope === 'forum' && hasForum ? fid : null);
  const hasEnabledModel = $derived(data.providers.value.some((p) => p.enabled && p.base_url.trim() && p.model_name.trim()));
  const validDrafts = $derived(drafts.filter((d) => d.title.trim() && d.content.trim()));

  async function generateDrafts() {
    const text = instruction.trim();
    if (!text || generating) return;
    generating = true;
    error = null;
    try {
      const res = await api.teachKnowledge({
        fid: effectiveFid,
        instruction: text,
        sample_text: sampleText.trim() || null,
      });
      usedLlm = res.used_llm;
      warnings = res.warnings;
      drafts = res.drafts.map((d) => ({
        ...d,
        id: d.id || newId(),
        scope: effectiveFid ? 'forum' : 'global',
        fid: effectiveFid,
        user_modified: true,
        shared_with_assistant: true,
        shared_with_analysis: true,
      }));
      summarySuggestion = res.forum_summary_suggestion?.trim() ?? '';
      applySummary = Boolean(summarySuggestion && effectiveFid);
    } catch (e) {
      error = errorText(e);
    } finally {
      generating = false;
    }
  }

  function removeDraft(index: number) {
    drafts = drafts.filter((_, i) => i !== index);
  }

  async function confirmSave() {
    if (saving || (!validDrafts.length && !(applySummary && summarySuggestion.trim() && effectiveFid))) return;
    saving = true;
    error = null;
    try {
      const now = new Date().toISOString();
      const saved: LoreEntry[] = [];
      for (const item of validDrafts) {
        const payload: LoreEntry = {
          ...$state.snapshot(item),
          id: item.id || newId(),
          scope: effectiveFid ? 'forum' : 'global',
          fid: effectiveFid,
          user_modified: true,
          updated_at: now,
        };
        const created = await api.createLore(payload);
        saved.push(created);
        if (data.lore.loaded) {
          data.lore.value = upsert(data.lore.value, created);
        }
      }

      let updatedSummary: string | null = null;
      if (applySummary && summarySuggestion.trim() && effectiveFid) {
        const current = await api.getAnalysisProfile(effectiveFid);
        const nextSummary = summarySuggestion.trim();
        await api.saveAnalysisProfile(effectiveFid, {
          ...current,
          fid: effectiveFid,
          fname: current.fname || fname,
          forum_summary: nextSummary,
          updated_at: now,
        });
        updatedSummary = nextSummary;
      }

      ui.toast('已记住，巡检、分析与 AI 助手已同步生效', 'success');
      onsaved?.(saved, updatedSummary);
      onclose();
    } catch (e) {
      error = errorText(e);
    } finally {
      saving = false;
    }
  }
</script>

<Modal title="教 AI 一句" width={620} locked={saving} {onclose}>
  <div class="flex flex-col {ui.shortViewport ? 'gap-2' : 'gap-3.5'}" data-testid="teach-knowledge-modal">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex items-center gap-1.5 text-xs">
        <span class="text-ink-3">生效范围</span>
        <div class="inline-flex rounded-lg border border-line bg-sunken/60 p-0.5" role="radiogroup" aria-label="生效范围">
          {#if hasForum}
            <button
              type="button"
              role="radio"
              aria-checked={scope === 'forum'}
              class="min-h-8 rounded-md px-2.5 py-1 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {scope === 'forum'
                ? 'bg-panel font-medium text-ink shadow-xs dark:bg-white/[0.12] dark:ring-1 dark:ring-white/[0.12]'
                : 'text-ink-3 hover:text-ink'}"
              onclick={() => (scope = 'forum')}
            >
              仅本吧（{forumTitle(fname || `fid:${fid}`)}）
            </button>
          {/if}
          <button
            type="button"
            role="radio"
            aria-checked={scope === 'global'}
            class="min-h-8 rounded-md px-2.5 py-1 text-xs transition-colors max-md:min-h-9 pointer-coarse:min-h-9 {scope === 'global'
              ? 'bg-panel font-medium text-ink shadow-xs dark:bg-white/[0.12] dark:ring-1 dark:ring-white/[0.12]'
              : 'text-ink-3 hover:text-ink'}"
            onclick={() => (scope = 'global')}
          >
            所有贴吧
          </button>
        </div>
      </div>
      {#if drafts.length > 0}
        <Badge tone={usedLlm ? 'accent' : 'neutral'}>{usedLlm ? '已由模型起草' : '已生成草稿'}</Badge>
      {/if}
    </div>

    <Field label="用一句话说明">
      <textarea
        class="field resize-none text-xs"
        rows={ui.shortViewport ? 2 : 3}
        bind:value={instruction}
        disabled={generating || saving}
        data-testid="teach-instruction-input"
        placeholder="例如：本吧说「出大米」是闲置交易，不要误判为引流；或解释黑话"
      ></textarea>
    </Field>

    <details class="rounded-lg border border-line bg-sunken/30 px-3 py-2" open={Boolean(sampleText.trim())}>
      <summary class="cursor-pointer text-xs text-ink-2">附带原帖或发言摘录（选填）</summary>
      <textarea
        class="field mt-2 text-xs"
        rows="2"
        bind:value={sampleText}
        disabled={generating || saving}
        data-testid="teach-sample-input"
        placeholder="贴入触发误判或包含该黑话的原帖片段"
      ></textarea>
    </details>

    {#if data.providers.loaded && !hasEnabledModel}
      <p class="rounded-lg border border-warn/30 bg-warn-soft/50 px-3 py-2 text-xs leading-relaxed text-warn-text" data-testid="teach-no-model-hint">
        尚未配置可用模型接口，点击生成将使用本地规则草稿。如需 AI 自动总结黑话边界，请前往「设置 › 模型提供商」添加模型。
      </p>
    {/if}

    <div class="flex items-center justify-end gap-2">
      <button
        type="button"
        class="btn h-8 gap-1.5 px-3 text-xs {drafts.length === 0 ? 'btn-primary' : ''}"
        data-testid="teach-generate-btn"
        disabled={generating || saving || !instruction.trim()}
        onclick={() => void generateDrafts()}
      >
        <Sparkles size={13} />
        <span>{generating ? '正在生成草稿…' : drafts.length > 0 ? '重新生成草稿' : '生成词条草稿'}</span>
      </button>
    </div>

    {#if error}
      <p class="rounded-lg bg-danger-soft/50 px-3 py-2 text-xs text-danger-text" role="alert">{error}</p>
    {/if}

    {#if warnings.length > 0}
      <div class="rounded-lg bg-warn-soft/50 px-3 py-2 text-xs text-warn-text">
        {#each warnings as w, i (i)}
          <p>{w}</p>
        {/each}
      </div>
    {/if}

    {#if drafts.length > 0}
      <div class="space-y-2.5 border-t border-line pt-3" data-testid="teach-drafts-list">
        {#each drafts as item, i (item.id || i)}
          <div class="space-y-2 rounded-xl border border-line bg-panel p-3">
            <div class="flex items-center gap-2">
              <input
                class="field h-7 flex-1 text-xs font-medium"
                bind:value={item.title}
                placeholder="词条标题"
                aria-label="词条标题"
              />
              <input
                class="field h-7 w-24 text-xs"
                bind:value={item.category}
                placeholder="分类"
                aria-label="词条分类"
              />
              <button
                type="button"
                class="btn btn-quiet btn-icon size-7 text-ink-3 hover:text-danger-text"
                aria-label="移除草稿"
                onclick={() => removeDraft(i)}
              >
                <Trash2 size={13} />
              </button>
            </div>
            <ListInput bind:values={item.primary_keywords} label="触发词" placeholder="输入关键词后回车" />
            <Field label="释义与判断口径">
              <textarea class="field text-xs" rows="2" bind:value={item.content}></textarea>
            </Field>
            <div class="grid gap-2 sm:grid-cols-2">
              <ListInput bind:values={item.positive_examples} label="正例（算违规/符合）" placeholder="可选" />
              <ListInput bind:values={item.negative_examples} label="反例（正常讨论/放行）" placeholder="可选" />
            </div>
            <div class="flex flex-wrap items-center gap-4 text-xs text-ink-2">
              <label class="flex items-center gap-1.5">
                <input type="checkbox" bind:checked={item.always_active} />
                常驻参考
              </label>
              <label class="flex items-center gap-1.5">
                <input type="checkbox" bind:checked={item.shared_with_analysis} />
                同步给分析
              </label>
              <label class="flex items-center gap-1.5">
                <input type="checkbox" bind:checked={item.shared_with_assistant} />
                同步 AI 助手
              </label>
            </div>
          </div>
        {/each}
      </div>
    {/if}

    {#if summarySuggestion && effectiveFid}
      <div class="space-y-1.5 rounded-xl border border-line bg-sunken/30 p-3">
        <label class="flex items-center gap-2 text-xs font-medium text-ink">
          <input type="checkbox" bind:checked={applySummary} />
          同步更新本吧一句话理解
        </label>
        <input
          class="field h-8 text-xs"
          bind:value={summarySuggestion}
          disabled={!applySummary || saving}
          aria-label="本吧一句话理解建议"
        />
      </div>
    {/if}
  </div>

  {#snippet footer()}
    <button type="button" class="btn h-8 px-3 text-xs" disabled={saving} onclick={onclose}>取消</button>
    <button
      type="button"
      class="btn btn-primary h-8 px-3 text-xs"
      data-testid="teach-confirm-btn"
      disabled={saving || (!validDrafts.length && !(applySummary && summarySuggestion.trim() && effectiveFid))}
      onclick={() => void confirmSave()}
    >
      {saving ? '正在保存…' : '确认记住'}
    </button>
  {/snippet}
</Modal>
