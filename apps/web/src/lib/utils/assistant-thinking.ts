export type ThinkingDisplay = 'hidden' | 'collapsed' | 'expanded';

export function resolveThinkingDisplay(
  globalPolicy: string | null | undefined,
  activePreset: { id: string; thinking_display?: string | null } | null,
): ThinkingDisplay {
  if (globalPolicy === 'always_hide') return 'hidden';
  if (globalPolicy === 'always_collapse') return 'collapsed';

  const display = activePreset?.thinking_display;
  if (display === 'hide') return 'hidden';
  if (display === 'hidden' || display === 'collapsed' || display === 'expanded') return display;

  return !activePreset || activePreset.id === 'builtin-default' || activePreset.id === 'builtin-tieba-pal'
    ? 'collapsed'
    : 'hidden';
}

const TAGS = ['think', 'thinking', 'thought'];
const DELIMITERS = TAGS.flatMap((tag) => [`<${tag}>`, `</${tag}>`]);

/** Parse an accumulated message snapshot, so SSE chunk boundaries cannot expose partial tags. */
export function parseAssistantThinking(
  content: string,
  nativeThinking: string | null = null,
  streaming = false,
): { content: string; thinking: string } {
  const lastBracket = content.lastIndexOf('<');
  if (lastBracket >= 0) {
    const tail = content.slice(lastBracket).toLowerCase();
    // Drop recognizable unfinished tags on interrupted or truncated replies too.
    if ((streaming || /^<\/?[a-z]/.test(tail)) &&
        DELIMITERS.some((delimiter) => delimiter !== tail && delimiter.startsWith(tail))) {
      content = content.slice(0, lastBracket);
    }
  }

  let visible = '';
  let tagged = '';
  let offset = 0;
  const openTags: string[] = [];
  for (const match of content.matchAll(/<(\/?)(thinking|think|thought)>/gi)) {
    const part = content.slice(offset, match.index);
    if (openTags.length > 0) tagged += part;
    else visible += part;

    const name = match[2].toLowerCase();
    if (!match[1]) openTags.push(name);
    else if (openTags.at(-1) === name) openTags.pop();
    offset = match.index + match[0].length;
  }
  if (openTags.length > 0) tagged += content.slice(offset);
  else visible += content.slice(offset);

  return { content: visible, thinking: [nativeThinking, tagged].filter(Boolean).join('\n\n') };
}
