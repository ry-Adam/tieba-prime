<script lang="ts">
  import ChevronDown from 'lucide-svelte/icons/chevron-down';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import CircleAlert from 'lucide-svelte/icons/circle-alert';
  import CircleCheck from 'lucide-svelte/icons/circle-check';
  import CircleX from 'lucide-svelte/icons/circle-x';
  import ListChecks from 'lucide-svelte/icons/list-checks';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import {
    cleanStepSummary,
    formatDurationMs,
    humanToolLabel,
    humanizeErrorText,
    normalizeStepStatus,
    type NormalizedStepStatus,
  } from './toolLabels';

  export interface ToolTraceStep {
    tool_name: string;
    label?: string | null;
    summary?: string | null;
    ok?: boolean;
    status?: string | null;
    input_summary?: string | null;
    output_summary?: string | null;
    duration_ms?: number | bigint | null;
    error?: string | null;
  }

  let {
    steps = [],
    streaming = false,
    activeLabel = null,
    defaultExpanded = false,
  }: {
    steps?: ToolTraceStep[];
    streaming?: boolean;
    activeLabel?: string | null;
    defaultExpanded?: boolean;
  } = $props();

  let expanded = $state(false);
  let userToggled = $state(false);
  let expandedDetails = $state<Record<number, boolean>>({});

  $effect(() => {
    if (!userToggled) {
      expanded = defaultExpanded;
    }
  });

  interface DisplayStep {
    idx: number;
    title: string;
    status: NormalizedStepStatus;
    durationText: string;
    inputText: string;
    resultText: string;
    isError: boolean;
  }

  const displaySteps = $derived.by<DisplayStep[]>(() => {
    const list: DisplayStep[] = steps.map((step, idx) => {
      const status = normalizeStepStatus(step);
      const inputText = cleanStepSummary(step.input_summary);
      const errorText = humanizeErrorText(step.error);
      const outText = cleanStepSummary(step.output_summary || step.summary);
      return {
        idx,
        title: humanToolLabel(step.tool_name, step.label),
        status,
        durationText: formatDurationMs(step.duration_ms),
        inputText,
        resultText: status === 'error' ? errorText || outText : outText || errorText,
        isError: status === 'error',
      };
    });

    if (streaming && activeLabel && !list.some((s) => s.status === 'running')) {
      list.push({
        idx: list.length,
        title: humanToolLabel(activeLabel, activeLabel),
        status: 'running',
        durationText: '',
        inputText: '',
        resultText: '',
        isError: false,
      });
    }
    return list;
  });

  const runningStep = $derived(
    [...displaySteps].reverse().find((s) => s.status === 'running') ?? null,
  );
  const errorCount = $derived(displaySteps.filter((s) => s.status === 'error').length);
  const confirmCount = $derived(displaySteps.filter((s) => s.status === 'confirm').length);
  const totalDurationMs = $derived(
    steps.reduce((sum, s) => {
      const raw = s.duration_ms;
      if (raw === null || raw === undefined) return sum;
      const n = typeof raw === 'bigint' ? Number(raw) : raw;
      return Number.isFinite(n) && n > 0 ? sum + n : sum;
    }, 0),
  );
  const totalDurationText = $derived(formatDurationMs(totalDurationMs));

  const headline = $derived.by(() => {
    if (runningStep) {
      return `正在${runningStep.title}…`;
    }
    if (streaming && activeLabel) {
      return `正在${humanToolLabel(activeLabel, activeLabel)}…`;
    }
    const base = `已完成 ${displaySteps.length} 步`;
    if (errorCount > 0) return `${base} · ${errorCount} 步失败`;
    if (confirmCount > 0) return `${base} · ${confirmCount} 项待确认`;
    return base;
  });

  const isRunning = $derived(Boolean(runningStep || (streaming && activeLabel)));

  function toggle() {
    userToggled = true;
    expanded = !expanded;
  }

  function toggleDetail(idx: number) {
    expandedDetails = { ...expandedDetails, [idx]: !expandedDetails[idx] };
  }

  function needsClamp(text: string): boolean {
    return text.length > 96;
  }

  function statusTag(status: NormalizedStepStatus): string {
    if (status === 'running') return '进行中';
    if (status === 'confirm') return '待确认';
    if (status === 'error') return '失败';
    return '';
  }
</script>

{#if displaySteps.length > 0}
  <div
    class={['trace-card', isRunning && 'running', !isRunning && errorCount > 0 && 'has-error']}
  >
    <button
      type="button"
      class="trace-head"
      aria-expanded={expanded}
      onclick={toggle}
    >
      <span class="trace-head-left">
        {#if isRunning}
          <span class="trace-pulse" aria-hidden="true"></span>
          <LoaderCircle size={13} class="animate-spin text-accent-text shrink-0" />
        {:else if errorCount > 0}
          <CircleX size={13} class="text-danger-text shrink-0" />
        {:else if confirmCount > 0}
          <CircleAlert size={13} class="text-warn-text shrink-0" />
        {:else}
          <ListChecks size={13} class="text-ok-text shrink-0" />
        {/if}

        <span class="trace-headline">{headline}</span>

        {#if isRunning && displaySteps.length > 1}
          <span class="trace-count">共 {displaySteps.length} 步</span>
        {/if}
      </span>

      <span class="trace-head-right">
        {#if totalDurationText}
          <span class="trace-dur">{totalDurationText}</span>
        {/if}
        {#if expanded}
          <ChevronDown size={14} class="text-ink-3 shrink-0" />
        {:else}
          <ChevronRight size={14} class="text-ink-3 shrink-0" />
        {/if}
      </span>
    </button>

    {#if expanded}
      <ol class="trace-timeline">
        {#each displaySteps as step (step.idx)}
          {const detailOpen = $derived(Boolean(expandedDetails[step.idx]))}
          {const tag = $derived(statusTag(step.status))}
          <li class={['trace-item', step.isError && 'is-error']}>
            <span class="trace-node" aria-hidden="true">
              {#if step.status === 'running'}
                <LoaderCircle size={13} class="animate-spin text-accent-text" />
              {:else if step.status === 'error'}
                <CircleX size={13} class="text-danger-text" />
              {:else if step.status === 'confirm'}
                <CircleAlert size={13} class="text-warn-text" />
              {:else}
                <CircleCheck size={13} class="text-ok-text" />
              {/if}
            </span>

            <div class="trace-content">
              <div class="trace-row-top">
                <span class="trace-step-title">{step.title}</span>
                {#if tag}
                  <span
                    class={[
                      'trace-pill',
                      step.status === 'running' && 'pill-running',
                      step.status === 'confirm' && 'pill-confirm',
                      step.status === 'error' && 'pill-error',
                    ]}
                  >
                    {tag}
                  </span>
                {/if}
                {#if step.durationText}
                  <span class="trace-step-dur">{step.durationText}</span>
                {/if}
              </div>

              {#if step.inputText}
                <div class="trace-meta-line">
                  <span class="trace-meta-key">条件</span>
                  <span class={['trace-meta-val', !detailOpen && needsClamp(step.inputText) && 'clamped']}>
                    {step.inputText}
                  </span>
                </div>
              {/if}

              {#if step.resultText}
                <div class="trace-meta-line">
                  <span class={['trace-meta-key', step.isError && 'key-error']}>
                    {step.isError ? '原因' : '结果'}
                  </span>
                  <span
                    class={[
                      'trace-meta-val',
                      step.isError && 'val-error',
                      !detailOpen && needsClamp(step.resultText) && 'clamped',
                    ]}
                  >
                    {step.resultText}
                  </span>
                </div>
              {/if}

              {#if needsClamp(step.inputText) || needsClamp(step.resultText)}
                <button
                  type="button"
                  class="trace-more"
                  onclick={() => toggleDetail(step.idx)}
                >
                  {detailOpen ? '收起详情' : '展开详情'}
                </button>
              {/if}
            </div>
          </li>
        {/each}
      </ol>
    {/if}
  </div>
{/if}

<style>
  .trace-card {
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--sunken);
    overflow: hidden;
  }

  .trace-card.running {
    border-color: color-mix(in srgb, var(--accent) 40%, var(--line));
    background: color-mix(in srgb, var(--accent-soft) 45%, var(--sunken));
  }

  .trace-card.has-error {
    border-color: color-mix(in srgb, var(--danger) 35%, var(--line));
  }

  .trace-head {
    width: 100%;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 7px 10px;
    text-align: left;
    font-size: 12.5px;
    color: var(--ink-2);
    transition: background-color 120ms ease;
    cursor: pointer;
  }

  .trace-head:hover {
    background: var(--hover);
  }

  .trace-head-left {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    flex: 1;
  }

  .trace-pulse {
    width: 6px;
    height: 6px;
    border-radius: 999px;
    background: var(--accent);
    flex: none;
    animation: trace-pulse 1.4s ease-in-out infinite;
  }

  .trace-headline {
    font-weight: 500;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .trace-count {
    flex: none;
    font-size: 11px;
    color: var(--ink-3);
  }

  .trace-head-right {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }

  .trace-dur {
    font-size: 11px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .trace-timeline {
    list-style: none;
    margin: 0;
    padding: 6px 10px 8px;
    border-top: 1px solid var(--line);
    background: var(--panel);
    display: flex;
    flex-direction: column;
    gap: 0;
  }

  .trace-item {
    position: relative;
    display: flex;
    align-items: flex-start;
    gap: 8px;
    padding: 5px 0;
  }

  .trace-item:not(:last-child)::before {
    content: '';
    position: absolute;
    left: 6px;
    top: 20px;
    bottom: -4px;
    width: 1px;
    background: var(--line);
  }

  .trace-node {
    position: relative;
    z-index: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 14px;
    height: 18px;
    flex: none;
    background: var(--panel);
  }

  .trace-content {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .trace-row-top {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    min-height: 18px;
  }

  .trace-step-title {
    font-size: 12.5px;
    font-weight: 500;
    color: var(--ink);
    line-height: 1.4;
  }

  .trace-pill {
    font-size: 10.5px;
    line-height: 1.4;
    padding: 0 5px;
    border-radius: 4px;
    font-weight: 500;
  }

  .pill-running {
    background: var(--accent-soft);
    color: var(--accent-text);
  }

  .pill-confirm {
    background: var(--warn-soft);
    color: var(--warn-text);
  }

  .pill-error {
    background: var(--danger-soft);
    color: var(--danger-text);
  }

  .trace-step-dur {
    margin-left: auto;
    font-size: 11px;
    color: var(--ink-3);
    font-variant-numeric: tabular-nums;
  }

  .trace-meta-line {
    display: flex;
    align-items: baseline;
    gap: 6px;
    font-size: 11.5px;
    line-height: 1.45;
    color: var(--ink-2);
  }

  .trace-meta-key {
    flex: none;
    font-size: 11px;
    color: var(--ink-3);
  }

  .trace-meta-key.key-error {
    color: var(--danger-text);
  }

  .trace-meta-val {
    min-width: 0;
    flex: 1;
    overflow-wrap: anywhere;
    word-break: break-word;
  }

  .trace-meta-val.val-error {
    color: var(--danger-text);
  }

  .trace-meta-val.clamped {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .trace-more {
    align-self: flex-start;
    margin-top: 1px;
    font-size: 11px;
    color: var(--accent-text);
    cursor: pointer;
  }

  .trace-more:hover {
    text-decoration: underline;
  }

  @keyframes trace-pulse {
    0%,
    100% {
      opacity: 1;
      transform: scale(1);
    }
    50% {
      opacity: 0.4;
      transform: scale(0.8);
    }
  }
</style>
