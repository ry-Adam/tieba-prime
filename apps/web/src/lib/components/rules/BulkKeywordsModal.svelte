<script lang="ts">
  import Modal from '$lib/components/ui/Modal.svelte';

  interface Props {
    existing: string[];
    title?: string;
    onimport: (added: string[]) => void;
    onclose: () => void;
  }

  let { existing, title = '批量导入关键词', onimport, onclose }: Props = $props();
  let raw = $state('');

  const MAX_LENGTH = 64;
  const MAX_BATCH = 200;

  // 不可见控制字符、零宽字符与双向控制字符（防隐写绕过与界面错位）
  const INVISIBLE_RE = /[\p{Cc}\u00AD\u200B-\u200F\u202A-\u202E\u2060-\u2064\u2066-\u2069\uFEFF]/gu;
  // 提示词边界标签变体（与 crates/engine/src/guardrails.rs 保持一致，含全角符号）
  const BOUNDARY_NAMES =
    'forum_rules|untrusted_[a-z0-9_]*|tieba_data|user_input|external_content|post_content|qr_text|system|assistant|user|developer|tool|tool_call|tool_result|function_call|function_response|instruction|prompt|context';
  const BOUNDARY_TAG_RE = new RegExp(
    `(?:<\\s*/?(?:${BOUNDARY_NAMES})(?:\\s[^>]*)?>|＜\\s*/?(?:${BOUNDARY_NAMES})(?:\\s[^＞]*)?＞|<\\|[^|>]*\\|>)`,
    'gi',
  );
  // 纯单字标点或通配符垃圾词
  const SINGLE_JUNK_RE = /^[\p{P}\p{S}\s*?.*+?^$|\\()[\]{}]$/u;

  function sanitizeKeyword(token: string): string | null {
    const cleaned = token
      .replace(INVISIBLE_RE, '')
      .replace(BOUNDARY_TAG_RE, '')
      .trim();
    if (!cleaned) return null;
    if (cleaned.length > MAX_LENGTH) return null;
    if (SINGLE_JUNK_RE.test(cleaned)) return null;
    // 排除全是标点或通配符的无效串
    if (/^[\p{P}\p{S}\s]+$/u.test(cleaned)) return null;
    return cleaned;
  }

  const parsed = $derived.by(() => {
    const parts = raw
      .split(/[\r\n,，、;；]+/)
      .map((s) => s.trim())
      .filter((s) => s.length > 0);
    const existingSet = new Set(existing.map((k) => k.trim().toLowerCase()));
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside $derived.by
    const seen = new Set<string>();
    const added: string[] = [];
    let duplicates = 0;
    let invalid = 0;
    let truncated = 0;

    for (const part of parts) {
      const cleaned = sanitizeKeyword(part);
      if (!cleaned) {
        invalid += 1;
        continue;
      }
      const dedupeKey = cleaned.toLowerCase();
      if (existingSet.has(dedupeKey) || seen.has(dedupeKey)) {
        duplicates += 1;
        continue;
      }
      if (added.length >= MAX_BATCH) {
        truncated += 1;
        continue;
      }
      seen.add(dedupeKey);
      added.push(cleaned);
    }

    return {
      recognized: parts.length,
      added,
      duplicates,
      invalid,
      truncated,
    };
  });

  function submit() {
    if (!parsed.added.length) return;
    onimport(parsed.added);
    onclose();
  }
</script>

<Modal {title} width={520} {onclose}>
  <div class="flex flex-col gap-3">
    <label class="flex flex-col gap-1.5">
      <span class="text-xs font-medium text-ink-2">粘贴关键词列表</span>
      <textarea
        class="field min-h-[168px] resize-y py-2.5 text-sm leading-relaxed"
        bind:value={raw}
        placeholder="支持换行、逗号、顿号或分号分隔，仅作为纯文字词条导入&#10;例如：代写，刷单、加微；私聊领"
      ></textarea>
    </label>

    <div class="flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-ink-3 tabular-nums">
      <span>识别 <strong class="font-medium text-ink-2">{parsed.recognized}</strong> 条</span>
      <span aria-hidden="true">·</span>
      <span>新增 <strong class="font-medium text-accent-text">{parsed.added.length}</strong> 条</span>
      <span aria-hidden="true">·</span>
      <span>重复跳过 {parsed.duplicates} 条</span>
      <span aria-hidden="true">·</span>
      <span>过滤无效 {parsed.invalid} 条</span>
    </div>

    {#if parsed.truncated > 0}
      <p class="rounded-lg bg-warn-soft px-3 py-2 text-xs text-warn-text">
        单次最多导入 {MAX_BATCH} 条，已自动保留前 {MAX_BATCH} 条，其余 {parsed.truncated} 条可分批导入。
      </p>
    {/if}
  </div>

  {#snippet footer()}
    <button type="button" class="btn" onclick={onclose}>取消</button>
    <button type="button" class="btn btn-primary" disabled={!parsed.added.length} onclick={submit}>
      导入 {parsed.added.length} 条关键词
    </button>
  {/snippet}
</Modal>
