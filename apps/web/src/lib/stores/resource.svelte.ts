import { errorText } from '../api';

/** 一份服务端列表：首次使用时加载，保留旧数据刷新，错误留在原地可重试。 */
export class Resource<T> {
  value = $state() as T;
  loading = $state(false);
  loaded = $state(false);
  error = $state<string | null>(null);
  #seq = 0;

  constructor(
    private readonly fetcher: () => Promise<T>,
    private readonly initial: T,
    /** 拿到新数据时顺手存一份快照 */
    private readonly onfresh?: (value: T) => void,
  ) {
    this.value = initial;
  }

  async load(): Promise<void> {
    const seq = ++this.#seq;
    this.loading = true;
    try {
      const value = await this.fetcher();
      if (seq !== this.#seq) return;
      this.value = value;
      this.error = null;
      this.loaded = true;
      this.onfresh?.(value);
    } catch (error) {
      if (seq === this.#seq) this.error = errorText(error);
    } finally {
      if (seq === this.#seq) this.loading = false;
    }
  }

  /** 先摆出上次的快照，随后由 load() 静默换新 */
  prime(value: T | null): void {
    if (value === null || this.loaded) return;
    this.value = value;
    this.loaded = true;
  }

  ensure(): void {
    if (!this.loaded && !this.loading && !this.error) void this.load();
  }

  reset(): void {
    this.#seq += 1;
    this.value = this.initial;
    this.loaded = false;
    this.loading = false;
    this.error = null;
  }
}

/** 按 id 写回列表：存在则替换，不存在则追加 */
export function upsert<T extends { id: string }>(list: T[], item: T, prepend = false): T[] {
  if (list.some((x) => x.id === item.id)) return list.map((x) => (x.id === item.id ? item : x));
  return prepend ? [item, ...list] : [...list, item];
}
