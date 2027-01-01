import { linkify } from '$lib/utils/links';
import { stripLinkMarks } from '$lib/utils/rich-link';

export interface TiebaEmoticonSpec {
  id: number;
  name: string;
}

export type RichSegment =
  | { kind: 'text'; text: string }
  | { kind: 'link'; text: string; href: string; label?: string }
  | { kind: 'mention'; text: string; username: string }
  | { kind: 'topic'; text: string; topic: string }
  | { kind: 'emoticon'; spec: TiebaEmoticonSpec; raw: string };

// 贴吧移动网页的 image_emoticon 对照表（tb3.bdstatic.com/tb/wise/hybrid-usergrow-base/static/js/util.d3a14d10.js）。
// 无后缀的「呵呵」使用 1 号图。62 和 86 同名，保留数字消息里的熊猫版，文字默认用黄脸版。
const EMOTICON_ID_TO_NAME: Readonly<Record<number, string>> = {
  1: '呵呵',
  2: '哈哈',
  3: '吐舌',
  4: '啊',
  5: '酷',
  6: '怒',
  7: '开心',
  8: '汗',
  9: '泪',
  10: '黑线',
  11: '鄙视',
  12: '不高兴',
  13: '真棒',
  14: '钱',
  15: '疑问',
  16: '阴险',
  17: '吐',
  18: '咦',
  19: '委屈',
  20: '花心',
  21: '呼~',
  22: '笑眼',
  23: '冷',
  24: '太开心',
  25: '滑稽',
  26: '勉强',
  27: '狂汗',
  28: '乖',
  29: '睡觉',
  30: '惊哭',
  31: '哼',
  32: '惊讶',
  33: '喷',
  34: '爱心',
  35: '心碎',
  36: '玫瑰',
  37: '礼物',
  38: '彩虹',
  39: '星星月亮',
  40: '太阳',
  41: '钱币',
  42: '灯泡',
  43: '茶杯',
  44: '蛋糕',
  45: '音乐',
  46: 'haha',
  47: '胜利',
  48: '大拇指',
  49: '弱',
  50: 'OK',
  61: '生气',
  62: '熊猫吃瓜',
  63: '扔便便',
  64: '惊恐',
  65: '哎呦',
  66: '小乖',
  67: '捂嘴笑',
  68: '你懂的',
  69: 'what',
  70: '酸爽',
  71: '呀咩爹',
  72: '笑尿',
  73: '挖鼻',
  74: '犀利',
  75: '小红脸',
  76: '懒得理',
  77: '沙发',
  78: '手纸',
  79: '香蕉',
  80: '便便',
  81: '药丸',
  82: '红领巾',
  83: '蜡烛',
  84: '三道杠',
  85: '暗中观察',
  86: '吃瓜',
  87: '喝酒',
  88: '嘿嘿嘿',
  89: '噗',
  90: '困成狗',
  91: '微微一笑',
  92: '托腮',
  93: '摊手',
  94: '柯基暗中观察',
  95: '欢呼',
  96: '炸药',
  97: '突然兴奋',
  98: '紧张',
  99: '黑头瞪眼',
  100: '黑头高兴',
  101: '不跟丑人说话',
  102: '么么哒',
  103: '亲亲才能起来',
  104: '伦家只是宝宝',
  105: '你是我的人',
  106: '假装看不见',
  107: '单身等撩',
  108: '吓到宝宝了',
  109: '哈哈哈',
  110: '嗯嗯',
  111: '好幸福',
  112: '宝宝不开心',
  113: '小姐姐别走',
  114: '小姐姐在吗',
  115: '小姐姐来啦',
  116: '小姐姐来玩呀',
  117: '我养你',
  118: '我是不会骗你的',
  119: '扎心了',
  120: '无聊',
  121: '月亮代表我的心',
  122: '来追我呀',
  123: '爱你的形状',
  124: '白眼',
  125: '奥特曼',
  126: '不听',
  127: '干饭',
  128: '望远镜',
  129: '菜狗',
  130: '老虎',
  131: '嗷呜',
  132: '烟花',
  133: '香槟',
  134: '文字啊',
  135: '文字对',
  136: '鼠1',
  137: '鼠2',
};

const ids = new Map(Object.entries(EMOTICON_ID_TO_NAME).map(([id, name]) => [name.toLowerCase(), Number(id)]));

// 兼容旧帖和常见俗称。官方没有单独的「狗头」，使用探头的柯基。
const aliases: Record<string, number> = {
  狗头: 94, 微笑: 1, 呵呵哒: 1, 斜眼笑: 25, 大笑: 2, 坏笑: 16, 邪恶: 16, 偷笑: 67,
  委屈巴巴: 19, 难过: 19, 流泪: 9, 大哭: 30, 发怒: 6, 鄙视你: 11, 吐血: 17,
  吃惊: 32, 色: 20, 墨镜: 5, 困: 29, 尴尬: 8, 升起: 31, 懒得理你: 76,
  赞: 48, 点赞: 48, 强: 48, 踩: 49, 耶: 47, 笑哭: 72, 破涕为笑: 72, 抠鼻: 73,
};
for (const [name, id] of Object.entries(aliases)) ids.set(name, id);

export function lookupTiebaEmoticon(name: string): TiebaEmoticonSpec | null {
  const key = name.trim();
  const id = ids.get(key.toLowerCase()) ?? (/^表情[1-9]\d{0,4}$/.test(key) ? Number(key.slice(2)) : 0);
  return id ? { id, name: key } : null;
}

export function emoticonUrl(id: number, remote = false): string {
  const local = id <= 50 || (id >= 61 && id <= 101) || (id >= 125 && id <= 137);
  const base = local && !remote
    ? `${import.meta.env.BASE_URL}emoticons/`
    : 'https://tb2.bdstatic.com/tb/editor/images/client/';
  return `${base}image_emoticon${id}.png`;
}

const EMOJI_PICKER_NAMES = [
  '滑稽', '哈哈', '笑眼', '乖', '阴险', '委屈', '怒', '汗', '黑线', '惊哭', '喷', '狂汗',
  '吃瓜', '狗头', '呵呵', '泪', '开心', '太开心', '捂嘴笑', '笑尿', '大拇指', '吐舌', '疑问', '暗中观察',
] as const;

export const EMOJI_PICKER_PRESETS: Array<{ name: string; code: string }> = (() => {
  const seen = new Set<string>();
  const out: Array<{ name: string; code: string }> = [];
  for (const name of EMOJI_PICKER_NAMES) {
    const id = ids.get(name);
    if (!id) continue;
    const canonical = EMOTICON_ID_TO_NAME[id];
    if (!canonical) continue;
    const code = `#(${canonical})`;
    if (seen.has(code)) continue;
    seen.add(code);
    out.push({ name, code });
  }
  return out;
})();

const RAW_PREFIX = 'image_emoticon';
const RAW_PREFIX_LEN = RAW_PREFIX.length;

function isAsciiWord(code: number): boolean {
  return (
    (code >= 48 && code <= 57) || // 0-9
    (code >= 65 && code <= 90) || // A-Z
    (code >= 97 && code <= 122) || // a-z
    code === 95 // _
  );
}

function isAsciiDigit(code: number): boolean {
  return code >= 48 && code <= 57;
}

function emoticonNameFromCode(code: string): string {
  const lower = code.trim().toLowerCase();
  if (lower === RAW_PREFIX) return '呵呵';
  if (!lower.startsWith(RAW_PREFIX)) return '表情';
  const suffix = lower.slice(RAW_PREFIX_LEN);
  if (!suffix || !/^\d+$/.test(suffix)) return '表情';
  const idx = Number.parseInt(suffix, 10);
  return EMOTICON_ID_TO_NAME[idx] ?? (idx > 0 && idx < 100000 ? `表情${idx}` : '表情');
}

/**
 * 前端兜底防线：把残留的裸 `image_emoticon`、`image_emoticon5`、
 * `[image_emoticon1]`、连续 `image_emoticonimage_emoticon` 规范化为标准中文表情标签。
 */
export function normalizeRawEmoticonTokens(text: string): string {
  if (!text || text.length < RAW_PREFIX_LEN || !/image_emoticon/i.test(text)) {
    return text;
  }
  const lowerText = text.toLowerCase();
  let out = '';
  let i = 0;
  let last = 0;
  let justReplaced = false;

  while (i + RAW_PREFIX_LEN <= text.length) {
    if (lowerText.startsWith(RAW_PREFIX, i)) {
      const precededByWord = !justReplaced && i > 0 && isAsciiWord(text.charCodeAt(i - 1));
      if (!precededByWord) {
        let end = i + RAW_PREFIX_LEN;
        while (end < text.length && isAsciiDigit(text.charCodeAt(end))) {
          end += 1;
        }
        const followedByNext =
          end + RAW_PREFIX_LEN <= text.length && lowerText.startsWith(RAW_PREFIX, end);
        const followedByWord = !followedByNext && end < text.length && isAsciiWord(text.charCodeAt(end));
        if (!followedByWord) {
          const label = emoticonNameFromCode(text.slice(i, end));
          // 若外层已带方括号（如 `[image_emoticon2]`），吞掉外层括号避免生成 `[[哈哈]]`
          const wrappedInBrackets = i > last && text.charCodeAt(i - 1) === 91 && text.charCodeAt(end) === 93;
          const sliceEnd = wrappedInBrackets ? i - 1 : i;
          const nextPos = wrappedInBrackets ? end + 1 : end;
          out += text.slice(last, sliceEnd);
          out += `[${label}]`;
          last = nextPos;
          i = nextPos;
          justReplaced = true;
          continue;
        }
      }
    }
    justReplaced = false;
    i += 1;
  }

  out += text.slice(last);
  return out;
}

const BRACKET_TOKEN_RE = /\[([^[\]\r\n]{1,16})\]|#\(([^()\r\n]{1,16})\)/g;
const MENTION_TOKEN_RE = /@([^\s@#，。！？、；：（）()【】[\]「」《》“”"'<>,;:!?]{1,32})/g;
const TOPIC_TOKEN_RE = /#([^\s#\r\n](?:[^#\r\n]{0,30}[^\s#\r\n])?)#/gu;
const TOPIC_HAS_WORD_RE = /[\p{L}\p{N}]/u;

function appendText(target: RichSegment[], value: string): void {
  if (!value) return;
  const prev = target[target.length - 1];
  if (prev && prev.kind === 'text') {
    prev.text += value;
  } else {
    target.push({ kind: 'text', text: value });
  }
}

function appendTextWithMentions(target: RichSegment[], value: string): void {
  if (!value) return;
  if (!value.includes('@')) {
    appendText(target, value);
    return;
  }
  MENTION_TOKEN_RE.lastIndex = 0;
  let last = 0;
  let match: RegExpExecArray | null;
  while ((match = MENTION_TOKEN_RE.exec(value)) !== null) {
    const start = match.index;
    // 排除邮箱地址（@ 紧贴 ASCII 字母/数字/._+- 之后）
    if (start > 0 && /[A-Za-z0-9._+-]/.test(value[start - 1])) {
      continue;
    }
    const username = match[1];
    if (!username) continue;
    if (start > last) {
      appendText(target, value.slice(last, start));
    }
    target.push({ kind: 'mention', text: match[0], username });
    last = start + match[0].length;
  }
  if (last < value.length) {
    appendText(target, value.slice(last));
  }
}

function appendTextWithTopics(target: RichSegment[], value: string): void {
  if (!value) return;
  if (!value.includes('#')) {
    appendTextWithMentions(target, value);
    return;
  }
  TOPIC_TOKEN_RE.lastIndex = 0;
  let last = 0;
  let match: RegExpExecArray | null;
  while ((match = TOPIC_TOKEN_RE.exec(value)) !== null) {
    const topic = match[1];
    if (!topic || !TOPIC_HAS_WORD_RE.test(topic)) {
      // 保留结尾 `#` 供后续可能紧邻的合法 `#话题#`（如 `#--#古巴#`）重新配对
      TOPIC_TOKEN_RE.lastIndex = match.index + match[0].length - 1;
      continue;
    }
    if (match.index > last) {
      appendTextWithMentions(target, value.slice(last, match.index));
    }
    target.push({ kind: 'topic', text: match[0], topic });
    last = match.index + match[0].length;
  }
  if (last < value.length) {
    appendTextWithMentions(target, value.slice(last));
  }
}

function parseEmoticonSegments(text: string, out: RichSegment[]): void {
  if (!text) return;
  if (!text.includes('[') && !text.includes('#(')) {
    appendTextWithTopics(out, text);
    return;
  }
  BRACKET_TOKEN_RE.lastIndex = 0;
  let last = 0;
  let match: RegExpExecArray | null;
  while ((match = BRACKET_TOKEN_RE.exec(text)) !== null) {
    const spec = lookupTiebaEmoticon(match[1] ?? match[2]);
    if (!spec) continue;
    if (match.index > last) {
      appendTextWithTopics(out, text.slice(last, match.index));
    }
    out.push({ kind: 'emoticon', spec, raw: match[0] });
    last = match.index + match[0].length;
  }
  if (last < text.length) {
    appendTextWithTopics(out, text.slice(last));
  }
}

/** 清理贴吧文本中的脏 BBCode 尾标签和空的「回复 @ :」前缀 */
export function cleanTiebaArtifacts(text: string): string {
  return text
    .replace(/\[\/url\]|\[url(?:=[^\]]*)?\]/gi, '')
    .replace(/^回复\s*@\s*[:：]\s*/u, '');
}

/** 将文本切分为纯文本、可点击链接与贴吧表情片段；非表情的 `[标签]` 原样保留 */
export function parseRichSegments(text: string, opts?: { linkify?: boolean }): RichSegment[] {
  if (!text) return [];
  const cleaned = cleanTiebaArtifacts(text);
  if (!cleaned) return [];
  const out: RichSegment[] = [];
  if (opts?.linkify === false) {
    parseEmoticonSegments(normalizeRawEmoticonTokens(stripLinkMarks(cleaned)), out);
    return out;
  }
  for (const part of linkify(cleaned)) {
    if (part.href) {
      out.push({ kind: 'link', text: part.text, href: part.href, label: part.label });
    } else {
      parseEmoticonSegments(normalizeRawEmoticonTokens(part.text), out);
    }
  }
  return out;
}
