import type { JsonValue } from '../types';

const SECRET_KEY = /(secret|token|password|passwd|api_?key|authorization|cookie|bduss|stoken|webhook|send_?key|credential)/i;
const MASK = '（已隐藏）';

export const isSecretName = (name: string): boolean => SECRET_KEY.test(name) || /^x-.*key$/i.test(name);

/** 展示给用户看的参数一律先过这里：密钥类字段只说明有值，不露出内容 */
export function redact(value: JsonValue, key = ''): JsonValue {
  if (value === null || value === '') return value;
  if (key && isSecretName(key) && typeof value !== 'boolean') return MASK;
  if (Array.isArray(value)) return value.map((item) => redact(item));
  if (typeof value === 'object') {
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, redact(v ?? null, k)]));
  }
  return value;
}
