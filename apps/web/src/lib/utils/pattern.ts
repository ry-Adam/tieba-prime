/** 规则由服务端执行，这里只做编辑时的即时提示，所以认得出的差异（开头的 (?i) 等）都先换算过来。 */
export function toRegExp(source: string): RegExp | null {
  const flags = source.match(/^\(\?([imsux]+)\)/);
  const body = flags ? source.slice(flags[0].length) : source;
  const extra = [...'ims'].filter((f) => flags?.[1].includes(f)).join('');
  for (const mode of [`u${extra}`, extra]) {
    try {
      return new RegExp(body, mode);
    } catch {
      // 换宽松模式再试一次
    }
  }
  return null;
}

export function regexProblem(source: string): string | null {
  if (toRegExp(source)) return null;
  const count = (ch: string) => [...source.replace(/\\./g, '')].filter((c) => c === ch).length;
  if (count('(') !== count(')')) return '圆括号没有成对';
  if (count('[') !== count(']')) return '方括号没有成对';
  if (/(^|[^\\])\\$/.test(source)) return '末尾多了一个反斜杠';
  return '看起来写法有误，请用试跑确认';
}
