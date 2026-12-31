import { api, errorText } from '$lib/api';
import { swrCache } from '$lib/stores/swr-cache';
import type { ContentSnapshot } from '$lib/types';
import { mergePosts, type PostFilter } from './profile-helpers';

const POSTS_PER_PAGE = 20;

export class ProfilePostsController {
  items = $state<ContentSnapshot[]>([]);
  hasMore = $state(false);
  loading = $state(false);
  loaded = $state(false);
  hidden = $state(false);
  error = $state<string | null>(null);
  filter = $state<PostFilter>('all');

  private page = 0;
  private seq = 0;

  reset(): void {
    this.seq += 1;
    this.items = [];
    this.page = 0;
    this.hasMore = false;
    this.loading = false;
    this.loaded = false;
    this.hidden = false;
    this.error = null;
    this.filter = 'all';
  }

  invalidate(): void {
    this.seq += 1;
    this.loading = false;
    this.loaded = false;
  }

  async load(key: string, localSnapshots: ContentSnapshot[] = [], more = false): Promise<void> {
    if (!key || (more && this.loading)) return;
    const mine = ++this.seq;
    const page = more ? this.page + 1 : 1;
    const cacheKey = `posts:${key}`;
    if (!more && !this.loaded) {
      const cached = swrCache.peek<{ items: ContentSnapshot[]; more: boolean }>(cacheKey);
      if (cached) {
        this.items = cached.items;
        this.page = 1;
        this.hasMore = cached.more;
        this.loaded = true;
      }
    }
    this.loading = true;
    this.error = null;
    try {
      const res = await api.getUserPosts(key, page, 30);
      if (mine !== this.seq) return;
      this.items = more ? mergePosts(this.items, res.items) : mergePosts(res.items, localSnapshots);
      this.page = page;
      this.hasMore = res.has_more || res.items.length >= POSTS_PER_PAGE;
      this.hidden = Boolean(res.is_hide_posts);
      this.loaded = true;
      if (!more) swrCache.stash(cacheKey, { items: this.items, more: this.hasMore });
    } catch (e) {
      if (mine === this.seq) this.error = errorText(e);
    } finally {
      if (mine === this.seq) this.loading = false;
    }
  }
}
