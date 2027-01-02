<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { tick, untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import BookMarked from 'lucide-svelte/icons/book-marked';
  import RotateCw from 'lucide-svelte/icons/rotate-cw';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import { api, errorText } from '$lib/api';
  import TeachKnowledgeModal from '$lib/components/knowledge/TeachKnowledgeModal.svelte';
  import Badge from '$lib/components/ui/Badge.svelte';
  import Modal from '$lib/components/ui/Modal.svelte';
  import State from '$lib/components/ui/State.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui, type InspectTarget } from '$lib/stores/ui.svelte';
  import type { InspectItemResponse } from '$lib/types';
  import { forumTitle, percent } from '$lib/utils/format';
  import { actionText, categoryText } from '$lib/utils/labels';
  import { newLore } from './factory';

  let { target, onclose }: { target: InspectTarget; onclose: () => void } = $props();

  let selectedPresetId = $state('');
  let userPickedPreset = $state(false);
  let lastTargetFid = $state<number | null>(null);
  let runSeq = 0;
  let result = $state<InspectItemResponse | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let teaching = $state(false);
  let taught = $state(false);
  let teachOpen = $state(false);
  let teachModalOpen = $state(false);
  let teachTitle = $state('');
  let teachKeywords = $state('');
  let teachContent = $state('');
  let teachFormEl = $state<HTMLElement>();

  const CONTENT_TYPE_LABEL: Record<string, string> = {
    thread: '主题帖',
    post: '楼层回复',
    comment: '楼中楼',
  };
  const contentTypeLabel = $derived(CONTENT_TYPE_LABEL[target.content_type] ?? target.content_type);

  const presets = $derived(
    data.presets.value.filter((p) => p.forum_fids.length === 0 || p.forum_fids.includes(target.fid)),
  );
  const defaultPatrolPreset = $derived(
    presets.find((p) => p.scope === 'forum_patrol' && p.enabled && p.forum_fids.includes(target.fid)) ??
      presets.find((p) => p.scope === 'forum_patrol' && p.enabled && p.forum_fids.length === 0) ??
      presets.find((p) => p.scope === 'forum_patrol' && p.forum_fids.includes(target.fid)) ??
      presets.find((p) => p.scope === 'forum_patrol') ??
      null,
  );

  function hasAction(action: string | null | undefined): boolean {
    const trimmed = (action ?? '').trim().toLowerCase();
    return Boolean(trimmed && trimmed !== 'none' && trimmed !== 'show' && trimmed !== 'allow');
  }

  function verdictLabel(res: InspectItemResponse): string {
    const cat = res.category?.trim();
    if (cat) return categoryText(cat);
    if (res.quick_filter_matched || hasAction(res.final_action)) return '命中规则';
    return '正常内容';
  }

  function verdictTone(res: InspectItemResponse): 'danger' | 'warn' | 'success' | 'info' {
    const cat = res.category?.trim().toLowerCase() ?? '';
    if (cat === 'clean' || cat === 'normal') return 'success';
    if (hasAction(res.live_action_preview) || hasAction(res.final_action)) return 'danger';
    if (res.quick_filter_matched) return 'warn';
    return 'success';
  }

  async function run(forceRefresh = false) {
    const mine = ++runSeq;
    loading = true;
    error = null;
    taught = false;
    teachOpen = false;
    try {
      const res = await api.inspectItem({
        preset_id: selectedPresetId || null,
        preset_override: null,
        fid: target.fid,
        forum_name: target.fname,
        tid: null,
        pid: null,
        thread_title: target.title,
        parent_content: null,
        content: target.content,
        content_type: target.content_type,
        author_name: target.author_name,
        author_level: target.author_level,
        author_ip: target.author_ip,
        user_tags: target.user_tags,
        has_images: target.has_images,
        run_model: true,
        force_refresh: forceRefresh,
        is_protected_user: target.is_protected_user ?? false,
      });
      if (mine !== runSeq) return;
      result = res;
    } catch (e) {
      if (mine !== runSeq) return;
      error = errorText(e);
    } finally {
      if (mine === runSeq) loading = false;
    }
  }

  $effect(() => {
    const fid = target.fid;
    untrack(() => {
      if (lastTargetFid !== fid) {
        lastTargetFid = fid;
        userPickedPreset = false;
        selectedPresetId = '';
      }
      void (async () => {
        if (!data.presets.loaded) {
          await data.presets.load();
        }
        if (fid !== target.fid) return;
        if (!userPickedPreset && data.showModTools && defaultPatrolPreset) {
          selectedPresetId = defaultPatrolPreset.id;
        }
        await run(false);
      })();
    });
  });

  function sanitizeText(raw: string): string {
    return raw
      .replace(/[\p{Cc}\p{Cf}]+/gu, ' ')
      .replace(/<[^>]*>/g, ' ')
      .replace(/\[\/?(?:system|assistant|user|instruction|prompt|untrusted|rule|context)[^\]]*\]/gi, ' ')
      .replace(/```+/g, ' ')
      .replace(/\s+/g, ' ')
      .trim();
  }

  function extractCandidateKeywords(res: InspectItemResponse): string {
    const cleaned = sanitizeText([res.cleaned_title, res.cleaned_content].filter(Boolean).join(' '));
    const fallback = sanitizeText([target.title, target.content].filter(Boolean).join(' '));
    const source = cleaned || fallback;
    if (!source) return '';
    const tokens = source
      .split(/[,，。！？!?；;：:\s、（）()【】[\]「」『』《》"'“”‘’]+/)
      .map((t) => t.trim())
      .filter((t) => t.length >= 2 && t.length <= 20);
    const unique: string[] = [];
    for (const token of tokens) {
      if (!unique.includes(token)) unique.push(token);
      if (unique.length >= 4) break;
    }
    if (unique.length > 0) return unique.join('，');
    return source.replace(/[,，]+/g, ' ').trim().slice(0, 20);
  }

  function openTeachForm() {
    if (!result || teaching || taught) return;
    const kw = extractCandidateKeywords(result);
    const firstKw = kw.split('，')[0]?.trim();
    const author = sanitizeText(target.author_name || '');
    const topic = (firstKw || author || '误判样本').slice(0, 20);
    teachTitle = `本吧放行例外：${topic}`;
    teachKeywords = kw;
    teachContent = `这类内容在${forumTitle(target.fname)}属于正常交流，后续遇到类似表达请优先放行，避免误判为「${verdictLabel(result)}」。`;
    teachOpen = true;
    void tick().then(() => teachFormEl?.scrollIntoView({ behavior: 'smooth', block: 'nearest' }));
  }

  async function submitTeach() {
    if (!result || teaching || taught) return;
    const title = sanitizeText(teachTitle);
    const content = sanitizeText(teachContent);
    if (!title || !content) return;
    const primary_keywords = teachKeywords
      .split(/[,，\n]/)
      .map((k) => sanitizeText(k))
      .filter(Boolean);
    teaching = true;
    try {
      const res = await api.saveLore(newLore({
        title,
        category: '放行例外',
        primary_keywords,
        content,
        scope: target.fid > 0 ? 'forum' : 'global',
        fid: target.fid > 0 ? target.fid : null,
      }));
      if (data.lore.loaded) {
        data.lore.value = [res, ...data.lore.value.filter((l) => l.id !== res.id)];
      }
      taught = true;
      teachOpen = false;
      ui.toast(`已为${forumTitle(target.fname)}记下放行例外`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      teaching = false;
    }
  }

  const rawText = $derived([target.title, target.content].filter(Boolean).join('\n\n'));
  const origDisplay = $derived(
    result ? [result.original_title, result.original_content].filter(Boolean).join('\n\n') : rawText,
  );
  const cleanedDisplay = $derived(
    result ? [result.cleaned_title, result.cleaned_content].filter(Boolean).join('\n\n') : '',
  );
  const canTeach = $derived(
    result !== null && (result.quick_filter_matched || hasAction(result.final_action) || hasAction(result.live_action_preview)),
  );
</script>

<Modal title="用规则验一下" width={680} {onclose}>
  <div class="flex flex-col gap-4" data-testid="inspect-item-modal">
    <p class="-mt-1 text-xs text-ink-3">{forumTitle(target.fname)} · {target.author_name || '匿名吧友'} · {contentTypeLabel}</p>

    <div class="flex flex-wrap items-center gap-2">
      <label class="text-xs text-ink-3" for="inspect-preset">策略方案</label>
      <Select
        id="inspect-preset"
        class="h-8 w-auto min-w-44 text-xs"
        title="选择策略方案"
        bind:value={selectedPresetId}
        options={[
          { value: '', label: '自动使用当前生效方案' },
          ...presets.map((p) => ({ value: p.id, label: `${p.name}${p.dry_run ? '（演练）' : ''}` })),
        ]}
        onchange={() => {
          userPickedPreset = true;
          void run(false);
        }}
      />
      <button
        type="button"
        class="btn btn-quiet ml-auto h-8 px-2.5 text-xs"
        disabled={loading}
        onclick={() => void run(true)}
      >
        <RotateCw size={13} class={loading ? 'animate-spin' : ''} />
        重新检查
      </button>
    </div>

    {#if loading && !result}
      <State compact loading />
    {:else if error && !result}
      <State compact title="检查失败" text={error} retry={() => void run(false)} />
    {:else if result}
      <!-- 最终结论 -->
      <div class="rounded-xl border border-line bg-sunken/40 p-4">
        <div class="flex flex-wrap items-center gap-2">
          <Badge tone={verdictTone(result)}>{verdictLabel(result)}</Badge>
          {#if result.dry_run && result.live_action_preview}
            <span class="text-xs text-ink-2">关闭演练后预计：{actionText(result.live_action_preview)}</span>
          {:else if hasAction(result.final_action)}
            <span class="text-xs text-ink-2">预计处置：{actionText(result.final_action)}</span>
          {/if}
          {#if result.preset_name}
            <span class="ml-auto text-xs text-ink-3">{result.preset_name}</span>
          {/if}
        </div>
        <div class="mt-2.5 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-ink-2">
          {#if result.confidence !== null}
            <span class="tabular-nums">把握：{percent(result.confidence)}</span>
          {/if}
          {#if result.cache_hit}<span class="text-ink-3">复用已有判断结果</span>{/if}
          {#if result.awaiting_model_review}<span class="text-warn-text">已命中初筛，等待智能复核</span>{/if}
          {#if result.dry_run}<Badge tone="warn">演练模式</Badge>{/if}
        </div>
        {#if result.reason}
          <p class="mt-2.5 text-sm leading-relaxed text-ink">{result.reason}</p>
        {/if}
      </div>

      <!-- 原文 vs 清洗后 -->
      <div class="grid gap-3 md:grid-cols-2">
        <div class="rounded-xl border border-line p-3">
          <p class="mb-1.5 text-xs font-medium text-ink-3">原始内容</p>
          <p class="max-h-36 overflow-y-auto whitespace-pre-wrap break-words text-xs leading-relaxed text-ink-2">
            {origDisplay || '（无文字内容）'}
          </p>
        </div>
        <div class="rounded-xl border {result.content_changed ? 'border-accent/40 bg-accent-soft/20' : 'border-line'} p-3">
          <div class="mb-1.5 flex flex-wrap items-center gap-1.5">
            <p class="text-xs font-medium text-ink-3">清洗后文本</p>
            {#if result.content_changed}
              <Badge tone="info">已清洗变体</Badge>
            {/if}
          </div>
          <p class="max-h-36 overflow-y-auto whitespace-pre-wrap break-words text-xs leading-relaxed text-ink">
            {cleanedDisplay || '（无文字内容）'}
          </p>
          {#if result.applied_cleaner_names.length > 0}
            <p class="mt-2 text-[11px] text-ink-3">
              生效清洗：{result.applied_cleaner_names.join('、')}
            </p>
          {/if}
        </div>
      </div>

      <!-- 命中路径 -->
      {#if result.traces.length > 0}
        <div>
          <p class="mb-2 text-xs font-medium text-ink-3">判定步骤</p>
          <ul class="flex flex-col gap-1.5">
            {#each result.traces as hit, idx (uniqueKey(`${hit.stage}-${idx}`, idx))}
              <li class="flex items-start gap-2 rounded-lg bg-sunken/50 px-3 py-2 text-xs">
                <Sparkles size={13} class="mt-0.5 shrink-0 text-accent-text" />
                <div class="min-w-0 flex-1">
                  <span class="font-medium text-ink">{hit.label}</span>
                  {#if hit.detail}
                    <p class="mt-0.5 text-ink-2 break-words">{hit.detail}</p>
                  {/if}
                </div>
              </li>
            {/each}
          </ul>
        </div>
      {/if}

      <!-- 命中词条 -->
      {#if result.matched_lore_titles.length > 0}
        <div>
          <p class="mb-1.5 text-xs font-medium text-ink-3">命中的吧规词条</p>
          <div class="flex flex-wrap gap-1.5">
            {#each result.matched_lore_titles as loreTitle, __i (uniqueKey(loreTitle, __i))}
              <span class="rounded-full bg-sunken px-2.5 py-1 text-xs text-ink-2">{loreTitle}</span>
            {/each}
          </div>
        </div>
      {/if}

      <!-- 教它记住：先人工确认并编辑 -->
      {#if teachOpen && !taught}
        <form
          bind:this={teachFormEl}
          class="flex flex-col gap-3 rounded-xl border border-line-strong bg-sunken/30 p-4"
          data-testid="inspect-teach-form"
          onsubmit={(e) => {
            e.preventDefault();
            void submitTeach();
          }}
        >
          <h3 class="text-sm font-medium text-ink">新增本吧放行例外</h3>
          <label class="flex flex-col gap-1">
            <span class="text-xs font-medium text-ink-2">规则名称</span>
            <input
              type="text"
              class="field text-sm"
              bind:value={teachTitle}
              maxlength="80"
              disabled={teaching}
              placeholder="例如：本吧放行例外：正常讨论"
            />
          </label>
          <label class="flex flex-col gap-1">
            <span class="text-xs font-medium text-ink-2">触发关键词（逗号分隔）</span>
            <input
              type="text"
              class="field text-sm"
              bind:value={teachKeywords}
              disabled={teaching}
              placeholder="例如：关键词一，关键词二"
            />
          </label>
          <label class="flex flex-col gap-1">
            <span class="text-xs font-medium text-ink-2">放行说明</span>
            <textarea
              class="field text-sm"
              rows="3"
              bind:value={teachContent}
              disabled={teaching}
              placeholder="说明为什么这类内容应优先放行"
            ></textarea>
          </label>
          <p class="text-xs leading-relaxed text-warn-text">
            保存后将作为本吧放行参考长期生效，请确认内容无误。
          </p>
          <div class="flex items-center justify-end gap-2">
            <button
              type="button"
              class="btn h-8 px-3 text-xs"
              disabled={teaching}
              onclick={() => (teachOpen = false)}
            >
              取消
            </button>
            <button
              type="submit"
              class="btn btn-primary h-8 px-3 text-xs"
              data-testid="inspect-teach-confirm-btn"
              disabled={teaching || !teachTitle.trim() || !teachContent.trim()}
            >
              {teaching ? '正在保存…' : '确认记住'}
            </button>
          </div>
        </form>
      {/if}
    {/if}
  </div>

  {#snippet footer()}
    {#if canTeach}
      <button
        type="button"
        class="btn mr-auto"
        data-testid="inspect-teach-btn"
        disabled={teaching || taught || teachOpen}
        onclick={openTeachForm}
      >
        <BookMarked size={14} />
        {taught ? '已教它记住' : teaching ? '正在保存…' : '判错了，教它记住'}
      </button>
    {:else if result}
      <button
        type="button"
        class="btn btn-quiet mr-auto text-xs"
        data-testid="inspect-correct-btn"
        onclick={() => (teachModalOpen = true)}
      >
        <BookMarked size={14} />
        纠正这条判断
      </button>
    {/if}
    {#if canTeach}
      <button
        type="button"
        class="btn btn-quiet text-xs"
        data-testid="inspect-correct-btn"
        onclick={() => (teachModalOpen = true)}
      >
        纠正这条判断
      </button>
    {/if}
    <button type="button" class="btn btn-primary" onclick={onclose}>完成</button>
  {/snippet}
</Modal>

{#if teachModalOpen}
  <TeachKnowledgeModal
    fid={target.fid > 0 ? target.fid : null}
    fname={target.fname}
    initialSampleText={rawText}
    onclose={() => (teachModalOpen = false)}
    onsaved={() => {
      taught = true;
      void run(false);
    }}
  />
{/if}
