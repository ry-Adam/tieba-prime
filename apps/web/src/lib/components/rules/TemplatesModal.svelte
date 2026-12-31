<script lang="ts">
  import { untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import Check from 'lucide-svelte/icons/check';
  import Filter from 'lucide-svelte/icons/filter';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import { api, errorText } from '$lib/api';
  import Badge from '$lib/components/ui/Badge.svelte';
  import Modal from '$lib/components/ui/Modal.svelte';
  import State from '$lib/components/ui/State.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { RulePreset, RuleScenarioTemplate } from '$lib/types';
  import { newId } from '$lib/utils/format';

  let {
    onclose,
    onapplied,
  }: {
    onclose: () => void;
    onapplied: (preset: RulePreset) => void;
  } = $props();

  let templates = $state<RuleScenarioTemplate[]>([]);
  let loading = $state(false);
  let error = $state<string | null>(null);
  let applyingId = $state<string | null>(null);

  const browseTemplates = $derived(templates.filter((t) => t.audience === 'browser'));
  const modTemplates = $derived(templates.filter((t) => t.audience === 'moderator'));

  async function load() {
    loading = true;
    error = null;
    try {
      templates = await api.ruleTemplates();
    } catch (e) {
      error = errorText(e);
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    untrack(() => void load());
  });

  async function applyTemplate(tpl: RuleScenarioTemplate) {
    if (applyingId) return;
    applyingId = tpl.id;
    try {
      const now = new Date().toISOString();
      const rawPreset = $state.snapshot(tpl.preset);
      const isPatrol = rawPreset.scope === 'forum_patrol';
      const presetToSave: RulePreset = {
        ...rawPreset,
        id: newId(),
        name: rawPreset.name || tpl.name,
        // 吧务模板默认开启演练模式，防止未调优就误删误封
        dry_run: isPatrol ? true : false,
        enabled: true,
        updated_at: now,
      };
      const savedPreset = await api.savePreset(presetToSave);
      data.presets.value = [savedPreset, ...data.presets.value.filter((p) => p.id !== savedPreset.id)];

      let addedLore = 0;
      for (const sample of tpl.sample_lore) {
        const savedLore = await api.saveLore({
          ...$state.snapshot(sample),
          id: newId(),
          updated_at: now,
        });
        if (data.lore.loaded) {
          data.lore.value = [savedLore, ...data.lore.value.filter((l) => l.id !== savedLore.id)];
        }
        addedLore++;
      }

      ui.toast(
        addedLore > 0
          ? `已创建「${savedPreset.name}」并导入 ${addedLore} 条参考词条`
          : `已创建「${savedPreset.name}」`,
        'success',
      );
      onapplied(savedPreset);
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      applyingId = null;
    }
  }
</script>

{#snippet cardGrid(list: RuleScenarioTemplate[])}
  <div class="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-3">
    {#each list as tpl, __i (uniqueKey(tpl.id, __i))}
      <article class="flex h-full flex-col rounded-xl border border-line bg-panel p-3.5 transition-colors hover:border-line-strong">
        <div class="flex flex-wrap items-start justify-between gap-2">
          <h4 class="text-sm font-semibold text-ink">{tpl.name}</h4>
          {#if tpl.audience === 'moderator'}
            <Badge tone="warn">默认演练</Badge>
          {:else}
            <Badge tone="info">逛吧清净</Badge>
          {/if}
        </div>
        <p class="mt-1 text-pretty text-xs leading-relaxed text-ink-2">{tpl.tagline}</p>
        {#if tpl.highlights.length}
          <ul class="mt-2 flex flex-col gap-1 border-t border-line/60 pt-2.5 text-xs text-ink-3">
            {#each tpl.highlights.slice(0, 4) as line, __i (uniqueKey(line, __i))}
              <li class="flex items-start gap-1.5">
                <Check size={13} class="mt-0.5 shrink-0 text-accent-text" />
                <span class="text-pretty">{line}</span>
              </li>
            {/each}
          </ul>
        {/if}
        <div class="mt-auto pt-3">
          <div class="flex flex-wrap items-center justify-between gap-2 border-t border-line pt-2.5">
            <span class="text-[11px] text-ink-3">
              {#if tpl.sample_lore.length}附 {tpl.sample_lore.length} 条参考词条{/if}
            </span>
            <button
              type="button"
              class="btn btn-primary h-8 px-3 text-xs"
              data-testid="apply-template-{tpl.id}"
              disabled={applyingId !== null}
              onclick={() => void applyTemplate(tpl)}
            >
              {applyingId === tpl.id ? '正在应用…' : '应用此模板'}
            </button>
          </div>
        </div>
      </article>
    {/each}
  </div>
{/snippet}

<Modal title="从场景模板创建" width={1040} {onclose}>
  <div class="flex flex-col gap-4 pb-1" data-testid="templates-modal">
    {#if loading}
      <State compact loading />
    {:else if error}
      <State compact title="场景模板加载失败" text={error} retry={load} />
    {:else if !templates.length}
      <State compact title="暂无可用模板" />
    {:else}
      {#if browseTemplates.length}
        <section>
          <div class="mb-2 flex items-center gap-2 text-sm font-medium text-ink">
            <Filter size={15} class="text-accent-text" />
            <span>逛吧清净（普通吧友）</span>
          </div>
          {@render cardGrid(browseTemplates)}
        </section>
      {/if}
      {#if modTemplates.length}
        <section>
          <div class="mb-2 flex items-center gap-2 text-sm font-medium text-ink">
            <ShieldCheck size={15} class="text-ok-text" />
            <span>贴吧护航（吧务巡检）</span>
          </div>
          {@render cardGrid(modTemplates)}
        </section>
      {/if}
    {/if}
  </div>
  {#snippet footer()}
    <button type="button" class="btn" onclick={onclose}>关闭</button>
  {/snippet}
</Modal>
