import { errorText, type ListPage } from '../api';
import { dedupeBy } from '../utils/dedupe';
import { swrCache } from './swr-cache';

interface FirstPage<T> {
  rows: T[];
  ended: boolean;
}

/**
 * 逐页累积的列表。
 * - 每次请求都带序号，切换贴吧或连续刷新时晚到的旧结果直接丢弃；
 * - 服务端说明了有没有下一页就照它的，没说明时翻到空页或重复页才算到底，不猜每页条数。
 */
export class PagedList<T> {
  rows = $state<T[]>([]);
  loading = $state(false);
  loaded = $state(false);
  ended = $state(false);
  error = $state<string | null>(null);
  #page = 0;
  #seq = 0;
  /** 处理过条目后后面的会往前补，下一次要从当前页重新接上 */
  #shifted = false;

  constructor(
    private readonly fetcher: (page: number) => Promise<ListPage<T>>,
    private readonly key: (row: T) => string | number,
    /** 给出后第一页会留快照，供 restore() 使用 */
    private readonly cacheKey?: () => string,
  ) {}

  /** 第一页也可能带重复主键，先按主键严格去重 */
  #clean(rows: T[]): T[] {
    return dedupeBy(rows, (row) => this.key(row));
  }

  /** 换了数据来源时先清空，避免把上一个贴吧的名单留在屏幕上 */
  reset(): void {
    this.#seq += 1;
    this.rows = [];
    this.loaded = false;
    this.loading = false;
    this.error = null;
  }

  /** 还没有内容时先摆出上次的第一页，随后仍要 reload() 换新 */
  restore(): void {
    if (this.loaded) return;
    const cached = this.cacheKey ? swrCache.peek<FirstPage<T>>(this.cacheKey()) : null;
    if (!cached) return;
    this.rows = this.#clean(cached.rows);
    this.ended = cached.ended;
    this.#page = 1;
    this.#shifted = false;
    this.loaded = true;
  }

  async reload(): Promise<void> {
    const mine = ++this.#seq;
    const cacheKey = this.cacheKey?.();
    this.loading = true;
    this.error = null;
    try {
      const page = await this.fetcher(1);
      if (mine !== this.#seq) return;
      const rows = this.#clean(page.items);
      this.rows = rows;
      this.#page = 1;
      this.#shifted = false;
      this.ended = page.has_more === false || !rows.length;
      if (cacheKey) swrCache.stash(cacheKey, { rows, ended: this.ended });
      this.loaded = true;
    } catch (error) {
      if (mine === this.#seq) this.error = errorText(error);
    } finally {
      if (mine === this.#seq) this.loading = false;
    }
  }

  async more(): Promise<void> {
    if (this.loading || this.ended) return;
    const mine = ++this.#seq;
    this.loading = true;
    this.error = null;
    try {
      let next = this.#shifted ? this.#page : this.#page + 1;
      for (;;) {
        const page = await this.fetcher(next);
        if (mine !== this.#seq) return;
        // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside async loader
        const known = new Set(this.rows.map((r) => String(this.key(r))));
        const fresh = page.items.filter((row) => {
          const k = String(this.key(row));
          if (!k || k === '0') return true;
          if (known.has(k)) return false;
          known.add(k);
          return true;
        });
        this.rows = [...this.rows, ...fresh];
        const refilled = this.#shifted && next === this.#page;
        this.#page = next;
        this.#shifted = false;
        this.ended = page.has_more === false || (!refilled && !fresh.length);
        if (this.ended || fresh.length) return;
        next += 1;
      }
    } catch (error) {
      if (mine === this.#seq) this.error = errorText(error);
    } finally {
      if (mine === this.#seq) this.loading = false;
    }
  }

  remove(match: (row: T) => boolean): void {
    const kept = this.rows.filter((row) => !match(row));
    if (kept.length === this.rows.length) return;
    this.rows = kept;
    this.#shifted = true;
    if (this.cacheKey) swrCache.forget(this.cacheKey());
    if (!kept.length && !this.ended) void this.reload();
  }
}
