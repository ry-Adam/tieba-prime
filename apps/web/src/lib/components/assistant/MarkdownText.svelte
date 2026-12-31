<script lang="ts">
  import Check from 'lucide-svelte/icons/check';
  import Copy from 'lucide-svelte/icons/copy';
  import { isPrimaryUnmodifiedClick, openTiebaLink } from '$lib/stores/deeplink.svelte';
  import { isTiebaLink } from '$lib/utils/tieba-link';
  import { copyText } from './clipboard';
  import { groupListItems, parseMarkdown, type InlineRun } from './markdownParser';

  let {
    content = '',
    compact = false,
  }: {
    content?: string;
    compact?: boolean;
  } = $props();

  const blocks = $derived(parseMarkdown(content));

  let copiedBlockIdx = $state<number | null>(null);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;

  $effect(() => {
    return () => {
      if (copyTimer) clearTimeout(copyTimer);
    };
  });

  async function copyCodeBlock(idx: number, code: string) {
    const ok = await copyText(code);
    if (!ok) return;
    copiedBlockIdx = idx;
    if (copyTimer) clearTimeout(copyTimer);
    copyTimer = setTimeout(() => {
      if (copiedBlockIdx === idx) copiedBlockIdx = null;
    }, 2000);
  }
</script>

{#snippet renderRuns(runs: InlineRun[])}
  {#each runs as r, idx (idx)}
    {#if r.kind === 'bold'}
      <strong class="md-strong">
        {#if r.children}{@render renderRuns(r.children)}{:else}{r.text}{/if}
      </strong>
    {:else if r.kind === 'italic'}
      <em class="md-em">
        {#if r.children}{@render renderRuns(r.children)}{:else}{r.text}{/if}
      </em>
    {:else if r.kind === 'strike'}
      <del class="md-del">
        {#if r.children}{@render renderRuns(r.children)}{:else}{r.text}{/if}
      </del>
    {:else if r.kind === 'code'}
      <code class="md-inline-code">{r.text}</code>
    {:else if r.kind === 'link'}
      <a
        class="md-link"
        href={r.href}
        target="_blank"
        rel="noopener noreferrer"
        onclick={(e) => {
          if (isPrimaryUnmodifiedClick(e) && isTiebaLink(r.href)) {
            e.preventDefault();
            e.stopPropagation();
            void openTiebaLink(r.href, { source: 'in-app' });
          }
        }}>{r.text}</a
      >
    {:else}
      {r.text}
    {/if}
  {/each}
{/snippet}

<div class={['md-root', compact && 'compact']}>
  {#each blocks as block, bIdx (bIdx)}
    {#if block.kind === 'heading'}
      {#if block.level === 1}
        <h2 class="md-h md-h1">{@render renderRuns(block.runs)}</h2>
      {:else if block.level === 2}
        <h3 class="md-h md-h2">{@render renderRuns(block.runs)}</h3>
      {:else if block.level === 3}
        <h4 class="md-h md-h3">{@render renderRuns(block.runs)}</h4>
      {:else}
        <h5 class="md-h md-h4">{@render renderRuns(block.runs)}</h5>
      {/if}
    {:else if block.kind === 'paragraph'}
      <p class="md-p">
        {#each block.lines as lineRuns, lIdx (lIdx)}
          {#if lIdx > 0}<br />{/if}
          {@render renderRuns(lineRuns)}
        {/each}
      </p>
    {:else if block.kind === 'blockquote'}
      <blockquote class="md-quote">
        {#each block.lines as lineRuns, lIdx (lIdx)}
          {#if lIdx > 0}<br />{/if}
          {@render renderRuns(lineRuns)}
        {/each}
      </blockquote>
    {:else if block.kind === 'list'}
      {const grouped = $derived(groupListItems(block.items))}
      {#if block.ordered}
        <ol class="md-list md-ol" start={block.start}>
          {#each grouped as entry, iIdx (iIdx)}
            <li value={entry.item.value}>
              {@render renderRuns(entry.item.runs)}
              {#if entry.children.length > 0}
                <ul class="md-sublist">
                  {#each entry.children as sub, sIdx (sIdx)}
                    <li>{@render renderRuns(sub.runs)}</li>
                  {/each}
                </ul>
              {/if}
            </li>
          {/each}
        </ol>
      {:else}
        <ul class="md-list md-ul">
          {#each grouped as entry, iIdx (iIdx)}
            <li class={entry.item.nested ? 'md-li-nested' : undefined}>
              {@render renderRuns(entry.item.runs)}
              {#if entry.children.length > 0}
                <ul class="md-sublist">
                  {#each entry.children as sub, sIdx (sIdx)}
                    <li>{@render renderRuns(sub.runs)}</li>
                  {/each}
                </ul>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    {:else if block.kind === 'code'}
      <div class="md-code-card">
        <div class="md-code-bar">
          <span class="md-code-lang">{block.lang || '代码片段'}</span>
          <button
            type="button"
            class={['md-code-copy', copiedBlockIdx === bIdx && 'copied']}
            onclick={() => void copyCodeBlock(bIdx, block.code)}
          >
            {#if copiedBlockIdx === bIdx}
              <Check size={12} />
              <span>已复制</span>
            {:else}
              <Copy size={12} />
              <span>复制</span>
            {/if}
          </button>
        </div>
        <pre class="md-pre"><code>{block.code}</code></pre>
      </div>
    {:else if block.kind === 'table'}
      <div class="md-table-wrap">
        <table class="md-table">
          <thead>
            <tr>
              {#each block.headers as hRuns, hIdx (hIdx)}
                <th
                  class={block.nowrapCols[hIdx] ? 'md-nowrap' : undefined}
                  style:text-align={block.alignments[hIdx] ?? 'left'}
                >
                  {@render renderRuns(hRuns)}
                </th>
              {/each}
            </tr>
          </thead>
          <tbody>
            {#each block.rows as rowCells, rIdx (rIdx)}
              <tr>
                {#each rowCells as cellRuns, cIdx (cIdx)}
                  <td
                    class={block.nowrapCols[cIdx] ? 'md-nowrap' : undefined}
                    style:text-align={block.alignments[cIdx] ?? 'left'}
                  >
                    {@render renderRuns(cellRuns)}
                  </td>
                {/each}
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {:else if block.kind === 'hr'}
      <hr class="md-hr" />
    {/if}
  {/each}
</div>

<style>
  .md-root {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
    max-width: 100%;
    width: 100%;
    box-sizing: border-box;
    font-size: 14.5px;
    line-height: 1.68;
    color: var(--ink);
    overflow-wrap: anywhere;
    word-break: break-word;
  }

  .md-root.compact {
    gap: 7px;
    font-size: 13.5px;
    line-height: 1.6;
  }

  .md-p {
    margin: 0;
  }

  .md-strong {
    font-weight: 600;
    color: var(--ink);
  }

  .md-em {
    font-style: italic;
  }

  .md-del {
    opacity: 0.65;
    text-decoration: line-through;
  }

  .md-h {
    margin: 6px 0 0;
    font-weight: 650;
    color: var(--ink);
    line-height: 1.38;
    letter-spacing: -0.01em;
  }

  .md-root > .md-h:first-child {
    margin-top: 0;
  }

  .md-h1 {
    font-size: 16.5px;
    padding-bottom: 4px;
    border-bottom: 1px solid var(--line);
  }

  .md-h2 {
    font-size: 15.5px;
  }

  .md-h3 {
    font-size: 14.5px;
  }

  .md-h4 {
    font-size: 14px;
    color: var(--ink-2);
  }

  .md-list {
    margin: 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .md-ol {
    list-style: decimal;
  }

  .md-ul {
    list-style: disc;
  }

  .md-list li {
    line-height: 1.62;
    padding-left: 2px;
  }

  .md-list li::marker {
    color: var(--ink-3);
  }

  .md-sublist {
    margin: 4px 0 2px;
    padding-left: 18px;
    list-style: circle;
    display: flex;
    flex-direction: column;
    gap: 3px;
    color: var(--ink-2);
  }

  .md-li-nested {
    color: var(--ink-2);
  }

  .md-quote {
    margin: 0;
    padding: 8px 12px;
    border-left: 3px solid var(--accent);
    background: var(--sunken);
    border-radius: 0 8px 8px 0;
    color: var(--ink-2);
    font-size: 13.5px;
    line-height: 1.6;
  }

  .md-inline-code {
    display: inline;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--sunken);
    border: 1px solid var(--line);
    color: var(--ink);
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 0.86em;
    line-height: 1.3;
    vertical-align: baseline;
  }

  .md-code-card {
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--sunken);
    overflow: hidden;
    max-width: 100%;
    width: 100%;
  }

  .md-code-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 5px 10px;
    border-bottom: 1px solid var(--line);
    background: var(--raised);
  }

  .md-code-lang {
    font-size: 11.5px;
    color: var(--ink-3);
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    text-transform: lowercase;
  }

  .md-code-copy {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px 7px;
    border-radius: 6px;
    font-size: 11.5px;
    color: var(--ink-2);
    background: transparent;
    transition: background-color 120ms ease, color 120ms ease;
    cursor: pointer;
  }

  @media (pointer: coarse), (max-width: 767px) {
    .md-code-copy {
      min-height: 36px;
      padding: 4px 10px;
    }
  }

  .md-code-copy:hover {
    background: var(--hover);
    color: var(--ink);
  }

  .md-code-copy.copied {
    color: var(--ok-text);
  }

  .md-pre {
    margin: 0;
    padding: 10px 12px;
    max-width: 100%;
    width: 100%;
    box-sizing: border-box;
    overflow-x: auto;
    -webkit-overflow-scrolling: touch;
    font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    font-size: 12.5px;
    line-height: 1.55;
    color: var(--ink);
  }

  .md-pre code {
    white-space: pre;
    word-break: normal;
    overflow-wrap: normal;
  }

  .md-table-wrap {
    width: 100%;
    max-width: 100%;
    overflow-x: auto;
    -webkit-overflow-scrolling: touch;
    border: 1px solid var(--line);
    border-radius: 10px;
    background: var(--panel);
  }

  .md-table {
    width: 100%;
    min-width: max-content;
    border-collapse: collapse;
    font-size: 13px;
    line-height: 1.5;
    font-variant-numeric: tabular-nums;
  }

  .md-table th,
  .md-table td {
    padding: 7px 10px;
    border-bottom: 1px solid var(--line);
    vertical-align: top;
    max-width: 240px;
    overflow-wrap: anywhere;
  }

  .md-table th {
    background: var(--sunken);
    font-weight: 600;
    color: var(--ink);
    white-space: nowrap;
  }

  .md-table tbody tr:last-child td {
    border-bottom: none;
  }

  .md-table tbody tr:hover td {
    background: var(--hover);
  }

  .md-table th.md-nowrap,
  .md-table td.md-nowrap {
    white-space: nowrap;
    word-break: keep-all;
    overflow-wrap: normal;
    max-width: none;
  }

  .md-link {
    color: var(--accent-text);
    text-decoration: underline;
    text-underline-offset: 2px;
    text-decoration-color: color-mix(in srgb, var(--accent-text) 45%, transparent);
    transition: text-decoration-color 120ms ease;
  }

  .md-link:hover {
    text-decoration-color: currentColor;
  }

  .md-hr {
    border: 0;
    border-top: 1px solid var(--line);
    margin: 4px 0;
  }
</style>
