<script lang="ts">
  import Plus from 'lucide-svelte/icons/plus';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import { api, errorText } from '$lib/api';
  import Modal from '$lib/components/ui/Modal.svelte';
  import Switch from '$lib/components/ui/Switch.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type {
    AnalysisDimension,
    AnalysisExemption,
    AnalysisForumRule,
    DraftProfilePreview,
    Forum,
    ForumAnalysisProfile,
    HistoryAnalysisResult,
  } from '$lib/types';
  import { forumTitle, splitList } from '$lib/utils/format';

  let { forum, onclose }: { forum: Forum; onclose: () => void } = $props();

  let loading = $state(true);
  let saving = $state(false);
  let drafting = $state(false);
  let confirmingSave = $state(false);
  let error = $state<string | null>(null);

  let mode = $state<'manual' | 'wizard'>('manual');
  let draftStep = $state<1 | 2 | 3 | 4>(1);
  let instruction = $state('');
  let samplePortraitsInput = $state('');
  let draftPreview = $state<DraftProfilePreview | null>(null);
  let draftError = $state<string | null>(null);
  let previewSampleResult = $state<HistoryAnalysisResult | null>(null);
  let testingSample = $state(false);

  // svelte-ignore state_referenced_locally
  let profile = $state<ForumAnalysisProfile>({
    fid: forum.fid,
    fname: forum.fname,
    forum_summary: '',
    dimensions: [],
    rules: [],
    exemptions: [],
    llm_prompt_extra: '',
    enabled_pack_ids: [],
    disabled_pack_ids: [],
    enabled: true,
    version: 1,
    updated_at: '',
  });

  function makeDimension(): AnalysisDimension {
    return { id: `dim_${Date.now()}`, label: '', description: '', keywords: [], weight: 1, enabled: true };
  }

  function makeRule(): AnalysisForumRule {
    return { id: `rule_${Date.now()}`, title: '', description: '', severity_hint: 'medium', enabled: true };
  }

  function makeExemption(): AnalysisExemption {
    return { id: `ex_${Date.now()}`, label: '', description: '', keywords: [], enabled: true };
  }

  async function loadProfile() {
    loading = true;
    error = null;
    try {
      const p = await api.getAnalysisProfile(forum.fid);
      profile = p;
    } catch (e) {
      error = errorText(e);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void loadProfile();
  });

  async function runDraft() {
    const text = instruction.trim();
    if (!text) {
      ui.toast('请先描述本吧关注的历史特征或防误伤口径');
      return;
    }
    drafting = true;
    draftError = null;
    try {
      const sample_portraits = splitList(samplePortraitsInput).slice(0, 3);
      const res = await api.draftAnalysisProfile(forum.fid, {
        instruction: text,
        fname: forum.fname,
        sample_portraits,
      });
      draftPreview = res;
      draftStep = 3;
    } catch (e) {
      draftError = errorText(e);
    } finally {
      drafting = false;
    }
  }

  function applyDraftToEditor() {
    if (!draftPreview) return;
    profile = {
      ...draftPreview.draft,
      fid: forum.fid,
      fname: forum.fname,
    };
    draftStep = 4;
    ui.toast('方案草稿已填入，请确认后保存', 'info');
  }

  async function testDraftSample() {
    const id = splitList(samplePortraitsInput)[0];
    if (!id) {
      ui.toast('请填写一个用户标识用于试跑对比');
      return;
    }
    testingSample = true;
    try {
      previewSampleResult = await api.runHistoryAnalysisQuick(id, { fid: forum.fid, force_refresh: true });
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      testingSample = false;
    }
  }

  async function confirmSave() {
    saving = true;
    try {
      const cleaned: ForumAnalysisProfile = {
        ...profile,
        fid: forum.fid,
        fname: forum.fname,
        dimensions: profile.dimensions.filter((d) => d.label.trim().length > 0),
        rules: profile.rules.filter((r) => r.title.trim().length > 0),
        exemptions: profile.exemptions.filter((ex) => ex.label.trim().length > 0),
      };
      const saved = await api.saveAnalysisProfile(forum.fid, cleaned);
      profile = saved;
      confirmingSave = false;
      ui.toast('已保存本吧分析口径', 'success');
      onclose();
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      saving = false;
    }
  }

  function updateDimKeywords(idx: number, raw: string) {
    profile.dimensions[idx].keywords = splitList(raw);
  }

  function updateExKeywords(idx: number, raw: string) {
    profile.exemptions[idx].keywords = splitList(raw);
  }
</script>

<Modal title="本吧历史分析口径 · {forumTitle(forum.fname)}" width={680} {onclose}>
  {#if loading}
    <div class="space-y-3 py-6" aria-busy="true">
      <div class="h-4 w-1/3 animate-pulse rounded-sm bg-sunken"></div>
      <div class="h-16 w-full animate-pulse rounded-lg bg-sunken"></div>
      <div class="h-24 w-full animate-pulse rounded-lg bg-sunken"></div>
    </div>
  {:else if error}
    <div class="rounded-lg border border-danger/30 bg-danger-soft/40 p-4 text-xs text-danger-text">
      {error}
    </div>
  {:else}
    <div class="space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-line pb-3">
        <div class="flex gap-1.5">
          <button
            type="button"
            class="btn h-8 px-3 text-xs {mode === 'manual' ? 'btn-primary' : ''}"
            onclick={() => (mode = 'manual')}
          >
            手动编辑口径
          </button>
          <button
            type="button"
            class="btn h-8 gap-1.5 px-3 text-xs {mode === 'wizard' ? 'btn-primary' : ''}"
            onclick={() => { mode = 'wizard'; if (draftStep === 1) draftStep = 2; }}
          >
            <Sparkles size={13} />让 AI 帮我设计方案
          </button>
        </div>
        <div class="flex items-center gap-2 text-xs text-ink-2">
          <span>启用本吧分析口径</span>
          <Switch checked={profile.enabled} label="启用本吧分析口径" onchange={(v) => (profile.enabled = v)} />
        </div>
      </div>

      {#if mode === 'wizard'}
        <div class="rounded-xl border border-accent/25 bg-accent-soft/35 p-4 space-y-3.5">
          <div class="flex items-center gap-2 text-xs font-medium text-accent-text">
            <span>第 {draftStep} / 4 步</span>
            <span>·</span>
            <span>
              {#if draftStep <= 2}描述分析需求
              {:else if draftStep === 3}预览方案并试跑对比
              {:else}确认方案并保存{/if}
            </span>
          </div>

          {#if draftStep <= 2}
            <label class="block space-y-1">
              <span class="text-xs font-medium text-ink">你想重点关注哪些历史发言特征？有哪些容易误伤的情况？</span>
              <textarea
                rows="3"
                bind:value={instruction}
                placeholder="例如：本吧主要关注引流卖课、反复开小号刷屏、跨吧引战等行为；但老吧友讨论行情或分享学习经验不要误标。"
                class="field w-full resize-y py-2 text-xs"
              ></textarea>
            </label>
            <label class="block space-y-1">
              <span class="text-xs text-ink-2">可选：填入 1–3 个用户标识，用于预览试跑对比</span>
              <input
                type="text"
                bind:value={samplePortraitsInput}
                placeholder="逗号分隔，留空也可以直接生成方案"
                class="field h-9 w-full text-xs"
              />
            </label>
            {#if draftError}
              <p class="text-xs text-danger-text">{draftError}</p>
            {/if}
            <div class="flex justify-end">
              <button
                type="button"
                class="btn btn-primary h-8 gap-1.5 px-3 text-xs"
                disabled={drafting}
                onclick={() => void runDraft()}
              >
                <Sparkles size={13} />{drafting ? '正在起草方案…' : '生成分析方案草稿'}
              </button>
            </div>
          {:else if draftStep === 3 && draftPreview}
            <div class="space-y-2 rounded-lg border border-line bg-panel p-3 text-xs">
              <p class="font-medium text-ink">草稿说明</p>
              <p class="leading-relaxed text-ink-2">{draftPreview.rationale || '已根据你的描述生成本吧分析口径草稿。'}</p>
              <div class="flex flex-wrap gap-1.5 pt-1">
                {#each draftPreview.draft.dimensions as d, __i (uniqueKey(d.id, __i))}
                  <span class="rounded-full bg-sunken px-2 py-0.5 text-[11px] text-ink">{d.label}</span>
                {/each}
                {#each draftPreview.draft.rules as r, __i (uniqueKey(r.id, __i))}
                  <span class="rounded-full bg-accent-soft px-2 py-0.5 text-[11px] text-accent-text">{r.title}</span>
                {/each}
              </div>
              {#if previewSampleResult}
                <div class="mt-2 rounded-lg bg-bg p-2.5 text-[11px] text-ink-2">
                  试跑结果：{previewSampleResult.summary || previewSampleResult.overall_hint}（命中 {previewSampleResult.evidences.length} 条依据）
                </div>
              {/if}
            </div>
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex gap-2">
                <button type="button" class="btn h-8 px-3 text-xs" onclick={() => (draftStep = 2)}>修改需求</button>
                <button type="button" class="btn h-8 px-3 text-xs" disabled={testingSample} onclick={() => void testDraftSample()}>
                  {testingSample ? '试跑中…' : '规则初筛试跑'}
                </button>
              </div>
              <button type="button" class="btn btn-primary h-8 px-3 text-xs" onclick={applyDraftToEditor}>
                填入并核对方案
              </button>
            </div>
          {:else}
            <p class="text-xs text-ink-2">草稿已填入下方表单，核对无误后点击「保存口径」即可生效。</p>
            <div class="flex justify-end">
              <button type="button" class="btn h-8 px-3 text-xs" onclick={() => (mode = 'manual')}>切换到表单微调</button>
            </div>
          {/if}
        </div>
      {/if}

      <label class="block space-y-1">
        <span class="text-xs font-medium text-ink">本吧氛围与关注简介</span>
        <textarea
          rows="2"
          bind:value={profile.forum_summary}
          placeholder="简要描述本吧讨论主题和希望参考的历史发言维度"
          class="field w-full resize-y py-2 text-xs"
        ></textarea>
      </label>

      <section class="space-y-2">
        <div class="flex items-center justify-between">
          <h3 class="text-xs font-semibold text-ink">关注维度与特征词</h3>
          <button type="button" class="btn btn-quiet h-7 gap-1 px-2 text-xs" onclick={() => (profile.dimensions = [...profile.dimensions, makeDimension()])}>
            <Plus size={12} />添加维度
          </button>
        </div>
        {#if profile.dimensions.length === 0}
          <p class="rounded-lg border border-dashed border-line px-3 py-3 text-center text-xs text-ink-3">暂未添加自定义维度，分析时将使用通用客观摘要</p>
        {:else}
          <div class="space-y-2">
            {#each profile.dimensions as dim, i (uniqueKey(dim.id, i))}
              <div class="space-y-2 rounded-lg border border-line bg-bg/40 p-3">
                <div class="flex items-center gap-2">
                  <input type="text" bind:value={dim.label} placeholder="维度名称（如：交易引流）" class="field h-8 flex-1 text-xs" />
                  <input type="number" min="0" max="5" step="0.5" bind:value={dim.weight} class="field h-8 w-20 text-xs tabular-nums" title="权重" />
                  <button type="button" class="btn btn-quiet btn-icon size-8 text-danger-text" aria-label="删除维度" onclick={() => (profile.dimensions = profile.dimensions.filter((_, idx) => idx !== i))}>
                    <Trash2 size={13} />
                  </button>
                </div>
                <input
                  type="text"
                  value={dim.keywords.join('，')}
                  oninput={(e) => updateDimKeywords(i, (e.currentTarget as HTMLInputElement).value)}
                  placeholder="特征词（逗号分隔）"
                  class="field h-8 w-full text-xs"
                />
                <input type="text" bind:value={dim.description} placeholder="说明（可选）" class="field h-8 w-full text-xs" />
              </div>
            {/each}
          </div>
        {/if}
      </section>

      <section class="space-y-2">
        <div class="flex items-center justify-between">
          <h3 class="text-xs font-semibold text-ink">关联贴吧标签与规则</h3>
          <button type="button" class="btn btn-quiet h-7 gap-1 px-2 text-xs" onclick={() => (profile.rules = [...profile.rules, makeRule()])}>
            <Plus size={12} />添加规则
          </button>
        </div>
        {#if profile.rules.length === 0}
          <p class="rounded-lg border border-dashed border-line px-3 py-3 text-center text-xs text-ink-3">未设置自定义关联判定规则</p>
        {:else}
          <div class="space-y-2">
            {#each profile.rules as rule, i (uniqueKey(rule.id, i))}
              <div class="flex flex-wrap items-center gap-2 rounded-lg border border-line bg-bg/40 p-2.5">
                <input type="text" bind:value={rule.title} placeholder="规则标题（如：高频引流）" class="field h-8 min-w-[140px] flex-1 text-xs" />
                <input type="text" bind:value={rule.description} placeholder="说明" class="field h-8 min-w-[180px] flex-[2] text-xs" />
                <button type="button" class="btn btn-quiet btn-icon size-8 text-danger-text" aria-label="删除规则" onclick={() => (profile.rules = profile.rules.filter((_, idx) => idx !== i))}>
                  <Trash2 size={13} />
                </button>
              </div>
            {/each}
          </div>
        {/if}
      </section>

      <section class="space-y-2">
        <div class="flex items-center justify-between">
          <h3 class="text-xs font-semibold text-ink">防误伤豁免</h3>
          <button type="button" class="btn btn-quiet h-7 gap-1 px-2 text-xs" onclick={() => (profile.exemptions = [...profile.exemptions, makeExemption()])}>
            <Plus size={12} />添加豁免
          </button>
        </div>
        {#if profile.exemptions.length === 0}
          <p class="rounded-lg border border-dashed border-line px-3 py-3 text-center text-xs text-ink-3">可配置老吧友讨论、正当求助等豁免场景</p>
        {:else}
          <div class="space-y-2">
            {#each profile.exemptions as ex, i (uniqueKey(ex.id, i))}
              <div class="space-y-2 rounded-lg border border-line bg-bg/40 p-2.5">
                <div class="flex items-center gap-2">
                  <input type="text" bind:value={ex.label} placeholder="豁免场景" class="field h-8 flex-1 text-xs" />
                  <button type="button" class="btn btn-quiet btn-icon size-8 text-danger-text" aria-label="删除豁免" onclick={() => (profile.exemptions = profile.exemptions.filter((_, idx) => idx !== i))}>
                    <Trash2 size={13} />
                  </button>
                </div>
                <input type="text" bind:value={ex.description} placeholder="判定说明" class="field h-8 w-full text-xs" />
                <input
                  type="text"
                  value={ex.keywords.join('，')}
                  oninput={(e) => updateExKeywords(i, (e.currentTarget as HTMLInputElement).value)}
                  placeholder="豁免关键词（可选，逗号分隔）"
                  class="field h-8 w-full text-xs"
                />
              </div>
            {/each}
          </div>
        {/if}
      </section>

      <label class="block space-y-1">
        <span class="text-xs font-medium text-ink">深度语义分析补充提示（可选）</span>
        <textarea
          rows="2"
          bind:value={profile.llm_prompt_extra}
          placeholder="补充给分析助手的客观判定要求，仅输出历史线索与客观依据"
          class="field w-full resize-y py-2 text-xs"
        ></textarea>
      </label>

      {#if confirmingSave}
        <div class="rounded-xl border border-accent/40 bg-accent-soft/40 p-3.5 text-xs">
          <p class="font-medium text-ink">确认保存{forumTitle(forum.fname)}的历史分析口径？</p>
          <p class="mt-1 text-ink-2">将保存 {profile.dimensions.filter((d) => d.label.trim()).length} 个关注维度、{profile.rules.filter((r) => r.title.trim()).length} 条关联规则与 {profile.exemptions.filter((e) => e.label.trim()).length} 条防误伤豁免。分析结果仅作客观参考，不会自动执行封禁。</p>
          <div class="mt-3 flex justify-end gap-2">
            <button type="button" class="btn h-8 px-3 text-xs" onclick={() => (confirmingSave = false)}>返回修改</button>
            <button type="button" class="btn btn-primary h-8 px-3 text-xs" disabled={saving} onclick={() => void confirmSave()}>
              {saving ? '保存中…' : '确认保存'}
            </button>
          </div>
        </div>
      {/if}
    </div>
  {/if}

  {#snippet footer()}
    <button type="button" class="btn" onclick={onclose}>取消</button>
    {#if !loading && !error && !confirmingSave}
      <button type="button" class="btn btn-primary" onclick={() => (confirmingSave = true)}>保存口径</button>
    {/if}
  {/snippet}
</Modal>
