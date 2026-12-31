/**
 * 纯 TypeScript Markdown AST 解析器（零原始 HTML 注入、零外部依赖，可在 Node 环境下直接单测）。
 * 支持标题（#–####）、粗体、斜体、删除线、行内代码、安全链接（仅放行 http/https）、
 * GFM 表格（含对齐与数字列防换行）、有序/无序嵌套列表、引用块、分隔线、围栏代码块。
 */

export type TableAlign = 'left' | 'center' | 'right';

export type InlineRun =
  | { kind: 'text'; text: string }
  | { kind: 'bold'; text: string; children?: InlineRun[] }
  | { kind: 'italic'; text: string; children?: InlineRun[] }
  | { kind: 'strike'; text: string; children?: InlineRun[] }
  | { kind: 'code'; text: string }
  | { kind: 'link'; text: string; href: string };

export interface ListItem {
  runs: InlineRun[];
  /** 是否为归属于上一条目的嵌套子项 */
  nested: boolean;
  /** 有序列表显式序号，避免嵌套子项或空行打断编号 */
  value?: number;
}

export interface GroupedListItem {
  item: ListItem;
  children: ListItem[];
}

export type MdBlock =
  | { kind: 'heading'; level: 1 | 2 | 3 | 4; runs: InlineRun[] }
  | { kind: 'paragraph'; lines: InlineRun[][] }
  | { kind: 'blockquote'; lines: InlineRun[][] }
  | { kind: 'list'; ordered: boolean; start: number; items: ListItem[] }
  | { kind: 'code'; lang: string; code: string }
  | {
      kind: 'table';
      headers: InlineRun[][];
      rows: InlineRun[][][];
      alignments: TableAlign[];
      nowrapCols: boolean[];
    }
  | { kind: 'hr' };

/**
 * 严格校验链接协议：仅放行标准 `https://` 与 `http://`，拒绝 `javascript:`、`data:`、`vbscript:` 等不安全协议。
 */
function stripControlChars(input: string): string {
  let out = '';
  for (let i = 0; i < input.length; i += 1) {
    const code = input.charCodeAt(i);
    if (code > 0x1f && code !== 0x7f) out += input[i];
  }
  return out;
}

export function safeHref(rawUrl: string): string | null {
  const cleaned = stripControlChars(rawUrl).trim();
  if (!/^https?:\/\//i.test(cleaned)) return null;
  try {
    const parsed = new URL(cleaned);
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') return null;
    return parsed.href;
  } catch {
    return null;
  }
}

function plainTextOf(runs: InlineRun[]): string {
  return runs.map((r) => r.text).join('');
}

function parseNestedChildren(inner: string, depth: number): { text: string; children?: InlineRun[] } {
  if (depth >= 2) return { text: inner };
  const nested = parseInline(inner, depth + 1);
  if (nested.length === 1 && nested[0].kind === 'text') {
    return { text: nested[0].text };
  }
  return { text: plainTextOf(nested), children: nested };
}

export function parseInline(input: string, depth = 0): InlineRun[] {
  if (!input) return [];
  const runs: InlineRun[] = [];
  const tokenRe =
    /`([^`\n]+)`|\[([^\]\n]+)\]\(([^)\s]+)\)|\*\*((?:[^*\n]|\*(?!\*))+)\*\*|__((?:[^_\n]|_(?!_))+)__|~~((?:[^~\n]|~(?!~))+)~~|\*([^*\n]+)\*/g;
  let cursor = 0;
  let match: RegExpExecArray | null;

  while ((match = tokenRe.exec(input)) !== null) {
    if (match.index > cursor) {
      runs.push({ kind: 'text', text: input.slice(cursor, match.index) });
    }
    if (match[1] !== undefined) {
      runs.push({ kind: 'code', text: match[1] });
    } else if (match[2] !== undefined && match[3] !== undefined) {
      const checked = safeHref(match[3]);
      if (checked) {
        runs.push({ kind: 'link', text: match[2], href: checked });
      } else {
        runs.push({ kind: 'text', text: match[2] });
      }
    } else if (match[4] !== undefined) {
      const parsed = parseNestedChildren(match[4], depth);
      runs.push({ kind: 'bold', text: parsed.text, ...(parsed.children ? { children: parsed.children } : {}) });
    } else if (match[5] !== undefined) {
      const parsed = parseNestedChildren(match[5], depth);
      runs.push({ kind: 'bold', text: parsed.text, ...(parsed.children ? { children: parsed.children } : {}) });
    } else if (match[6] !== undefined) {
      const parsed = parseNestedChildren(match[6], depth);
      runs.push({ kind: 'strike', text: parsed.text, ...(parsed.children ? { children: parsed.children } : {}) });
    } else if (match[7] !== undefined) {
      const parsed = parseNestedChildren(match[7], depth);
      runs.push({ kind: 'italic', text: parsed.text, ...(parsed.children ? { children: parsed.children } : {}) });
    }
    cursor = tokenRe.lastIndex;
  }

  if (cursor < input.length) {
    runs.push({ kind: 'text', text: input.slice(cursor) });
  }
  return runs;
}

export function splitTableRow(line: string): string[] {
  let trimmed = line.trim();
  if (trimmed.startsWith('|')) trimmed = trimmed.slice(1);
  if (trimmed.endsWith('|') && !trimmed.endsWith('\\|')) trimmed = trimmed.slice(0, -1);

  const cells: string[] = [];
  let current = '';
  for (let i = 0; i < trimmed.length; i += 1) {
    const ch = trimmed[i];
    if (ch === '\\' && trimmed[i + 1] === '|') {
      current += '|';
      i += 1;
    } else if (ch === '|') {
      cells.push(current.trim());
      current = '';
    } else {
      current += ch;
    }
  }
  cells.push(current.trim());
  return cells;
}

export function isTableSeparator(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed.includes('-')) return false;
  if (!trimmed.includes('|') && !/^:?-{2,}:?$/.test(trimmed)) return false;
  const cells = splitTableRow(trimmed);
  return cells.length > 0 && cells.every((c) => /^:?-{1,}:?$/.test(c));
}

function parseTableAlignments(line: string, colCount: number): TableAlign[] {
  const cells = splitTableRow(line);
  return Array.from({ length: colCount }, (_, idx) => {
    const raw = (cells[idx] ?? '').trim();
    const left = raw.startsWith(':');
    const right = raw.endsWith(':');
    if (left && right) return 'center';
    if (right) return 'right';
    return 'left';
  });
}

/** 紧凑的数字、等级、天数、耗时或日期列标记为不换行，避免窄屏表格被拆散 */
export function isNowrapCell(raw: string): boolean {
  const t = raw.trim();
  if (!t || t.length > 16) return false;
  return /^(?:Lv\.?\s*\d+|#?\d+|(?:[¥￥$]\s*)?-?[\d,]+(?:\.\d+)?\s*(?:元|条|楼|贴|帖|人|次|个|%|ms|s|分钟|小时|天|日)?|\d{4}[-/]\d{1,2}[-/]\d{1,2}|\d{1,2}:\d{2}(?::\d{2})?)$/i.test(
    t,
  );
}

const ORDERED_RE = /^(\d+)[.)]\s+(.*)$/;
const UNORDERED_RE = /^[-*+•]\s+(.*)$/;

function leadingSpaces(line: string): number {
  let count = 0;
  for (let i = 0; i < line.length; i += 1) {
    if (line[i] === ' ') count += 1;
    else if (line[i] === '\t') count += 2;
    else break;
  }
  return count;
}

function isBlockBoundary(line: string, nextLine: string | undefined): boolean {
  const cur = line.trim();
  if (!cur) return true;
  if (cur.startsWith('```') || cur.startsWith('~~~')) return true;
  if (/^([-*_])\1{2,}$/.test(cur)) return true;
  if (/^#{1,4}\s+/.test(cur)) return true;
  if (cur.startsWith('>')) return true;
  if (UNORDERED_RE.test(cur) || ORDERED_RE.test(cur)) return true;
  if (cur.includes('|') && nextLine !== undefined && isTableSeparator(nextLine)) return true;
  return false;
}

export function parseMarkdown(raw: string): MdBlock[] {
  const normalized = String(raw ?? '').replace(/\r\n?/g, '\n');
  const lines = normalized.split('\n');
  const blocks: MdBlock[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) {
      i += 1;
      continue;
    }

    // 围栏代码块（``` 或 ~~~）
    const fenceMatch = /^(`{3,}|~{3,})([^\s`~]*)/.exec(trimmed);
    if (fenceMatch) {
      const marker = fenceMatch[1][0];
      const markerLen = fenceMatch[1].length;
      const lang = (fenceMatch[2] ?? '').trim();
      const closeRe = new RegExp(`^${marker}{${markerLen},}\\s*$`);
      const codeLines: string[] = [];
      i += 1;
      while (i < lines.length && !closeRe.test(lines[i].trim())) {
        codeLines.push(lines[i]);
        i += 1;
      }
      if (i < lines.length) i += 1;
      blocks.push({ kind: 'code', lang, code: codeLines.join('\n') });
      continue;
    }

    // 分隔线
    if (/^([-*_])\1{2,}$/.test(trimmed)) {
      blocks.push({ kind: 'hr' });
      i += 1;
      continue;
    }

    // 标题（# / ## / ### / ####）
    const hMatch = /^(#{1,4})\s+(.+?)\s*#*$/.exec(trimmed);
    if (hMatch) {
      const level = Math.min(4, hMatch[1].length) as 1 | 2 | 3 | 4;
      blocks.push({ kind: 'heading', level, runs: parseInline(hMatch[2].trim()) });
      i += 1;
      continue;
    }

    // 引用块
    if (trimmed.startsWith('>')) {
      const qLines: InlineRun[][] = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        const stripped = lines[i].trim().replace(/^>\s?/, '');
        qLines.push(parseInline(stripped));
        i += 1;
      }
      blocks.push({ kind: 'blockquote', lines: qLines });
      continue;
    }

    // GFM 表格
    if (trimmed.includes('|') && i + 1 < lines.length && isTableSeparator(lines[i + 1])) {
      const headerRaw = splitTableRow(trimmed);
      const colCount = headerRaw.length;
      const alignments = parseTableAlignments(lines[i + 1], colCount);
      const headers = headerRaw.map((cell) => parseInline(cell));
      const rawRows: string[][] = [];
      const rows: InlineRun[][][] = [];
      i += 2;
      while (i < lines.length) {
        const cur = lines[i].trim();
        if (!cur || !cur.includes('|')) break;
        const cells = splitTableRow(cur);
        const normalizedCells = Array.from({ length: colCount }, (_, idx) => cells[idx] ?? '');
        rawRows.push(normalizedCells);
        rows.push(normalizedCells.map((cell) => parseInline(cell)));
        i += 1;
      }
      const nowrapCols = headerRaw.map((_, colIdx) => {
        if (rawRows.length === 0) return false;
        const nonEmpty = rawRows.map((r) => r[colIdx] ?? '').filter((v) => v.trim().length > 0);
        return nonEmpty.length > 0 && nonEmpty.every((v) => isNowrapCell(v));
      });
      blocks.push({ kind: 'table', headers, rows, alignments, nowrapCols });
      continue;
    }

    // 有序列表（保留连续序号，吸收夹杂在编号项之间的缩进/非缩进无序子项）
    const ordStart = ORDERED_RE.exec(trimmed);
    if (ordStart) {
      const startNum = Math.max(1, Number.parseInt(ordStart[1], 10) || 1);
      const items: ListItem[] = [];
      let currentNum = startNum;

      while (i < lines.length) {
        const curLine = lines[i];
        const curTrim = curLine.trim();
        if (!curTrim) {
          // 如果空行后面紧接下一个有序编号或缩进子项，则继续归入同一列表
          let peek = i + 1;
          while (peek < lines.length && !lines[peek].trim()) peek += 1;
          const nextTrim = lines[peek]?.trim() ?? '';
          if (ORDERED_RE.test(nextTrim) || (leadingSpaces(lines[peek] ?? '') >= 2 && UNORDERED_RE.test(nextTrim))) {
            i = peek;
            continue;
          }
          break;
        }
        const om = ORDERED_RE.exec(curTrim);
        if (om) {
          const parsedNum = Number.parseInt(om[1], 10);
          currentNum = Number.isFinite(parsedNum) && parsedNum > 0 ? parsedNum : currentNum + 1;
          items.push({ runs: parseInline(om[2].trim()), nested: false, value: currentNum });
          i += 1;
          continue;
        }
        const um = UNORDERED_RE.exec(curTrim);
        if (um) {
          items.push({ runs: parseInline(um[1].trim()), nested: true, value: currentNum });
          i += 1;
          continue;
        }
        break;
      }

      blocks.push({ kind: 'list', ordered: true, start: startNum, items });
      continue;
    }

    // 无序列表（支持缩进子项）
    const unordStart = UNORDERED_RE.exec(trimmed);
    if (unordStart) {
      const baseIndent = leadingSpaces(line);
      const items: ListItem[] = [];

      while (i < lines.length) {
        const curLine = lines[i];
        const curTrim = curLine.trim();
        if (!curTrim) {
          let peek = i + 1;
          while (peek < lines.length && !lines[peek].trim()) peek += 1;
          if (peek < lines.length && UNORDERED_RE.test(lines[peek].trim())) {
            i = peek;
            continue;
          }
          break;
        }
        const um = UNORDERED_RE.exec(curTrim);
        if (um) {
          const indent = leadingSpaces(curLine);
          items.push({ runs: parseInline(um[1].trim()), nested: indent > baseIndent });
          i += 1;
          continue;
        }
        const om = ORDERED_RE.exec(curTrim);
        if (om && leadingSpaces(curLine) > baseIndent) {
          items.push({ runs: parseInline(`${om[1]}. ${om[2].trim()}`), nested: true });
          i += 1;
          continue;
        }
        break;
      }

      blocks.push({ kind: 'list', ordered: false, start: 1, items });
      continue;
    }

    // 普通段落
    const pLines: InlineRun[][] = [];
    while (i < lines.length) {
      if (pLines.length > 0 && isBlockBoundary(lines[i], lines[i + 1])) break;
      pLines.push(parseInline(lines[i].trimEnd()));
      i += 1;
    }
    if (pLines.length > 0) {
      blocks.push({ kind: 'paragraph', lines: pLines });
    }
  }

  return blocks;
}

/**
 * 将扁平 `ListItem[]` 分组为语义化父项 + 嵌套子项，确保渲染合法的嵌套列表结构。
 */
export function groupListItems(items: ListItem[]): GroupedListItem[] {
  const groups: GroupedListItem[] = [];
  for (const item of items) {
    if (item.nested && groups.length > 0) {
      groups[groups.length - 1].children.push(item);
    } else {
      groups.push({ item, children: [] });
    }
  }
  return groups;
}
