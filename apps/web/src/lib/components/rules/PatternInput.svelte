<script lang="ts">
  import { regexProblem, toRegExp } from '$lib/utils/pattern';
  import ListInput from '../ui/ListInput.svelte';

  let { values = $bindable() }: { values: string[] } = $props();
  let trial = $state('');
  const problems = $derived(values.map((value) => ({ value, problem: regexProblem(value) })).filter((p) => p.problem));
  const hits = $derived(trial ? values.filter((value) => toRegExp(value)?.test(trial)) : []);
</script>

<ListInput raw bind:values label="文字规律" placeholder="输入一条写法后按回车" />
<p class="mt-1 text-[11px] text-ink-3">
  用高级匹配模式描述一类文字。例如 <code class="rounded-sm bg-sunken px-1 text-ink-2">加[vV微]\s*\w+</code> 能认出「加V abc123」「加微 abc123」。
</p>
{#each problems as item (item.value)}
  <p class="mt-1 text-[11px] text-warn-text" role="alert"><span class="font-mono break-all">{item.value}</span> {item.problem}</p>
{/each}
{#if values.length}
  <div class="mt-1.5 flex flex-wrap items-center gap-2">
    <input class="field h-7 min-w-0 flex-1 px-2 text-xs" bind:value={trial} placeholder="输入一句话测试识别" aria-label="试一句话" />
    {#if trial}<span class="shrink-0 text-[11px] {hits.length ? 'text-ok-text' : 'text-ink-3'}" role="status">{hits.length ? `能认出，符合 ${hits.length} 条` : '认不出来'}</span>{/if}
  </div>
{/if}
