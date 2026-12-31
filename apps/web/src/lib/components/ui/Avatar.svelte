<script lang="ts">
  import { avatarProxyUrl } from '$lib/utils/links';
  let {
    src,
    name,
    size = 36,
    square = false,
    seed,
    eager = false,
    priority = false,
  }: {
    src: string;
    name: string;
    size?: number;
    square?: boolean;
    seed?: string;
    eager?: boolean;
    priority?: boolean;
  } = $props();
  const url = $derived(avatarProxyUrl(src, size));
  const shouldLoadEager = $derived(priority || eager);
  /** 最近一次加载结果，连同地址一起记，换了头像后旧结果自动作废 */
  let settled = $state<{ url: string; ok: boolean } | null>(null);
  const outcome = $derived(settled?.url === url ? settled.ok : null);
  const status = $derived(!url ? 'empty' : outcome ? 'loaded' : 'fallback');
  const hue = $derived(
    [...(seed || name)].reduce((sum, ch, idx) => sum + ch.codePointAt(0)! * (7 + idx * 3), 0) % 360,
  );
  let imgEl = $state<HTMLImageElement | null>(null);
  $effect(() => {
    const currentUrl = url;
    if (imgEl && currentUrl && imgEl.complete && imgEl.naturalWidth > 0) {
      settled = { url: currentUrl, ok: true };
    }
  });
</script>

<!-- 首字一直垫在底下，图片真正加载好才盖上去，所以加载中和加载失败都不会出现空白圆 -->
<span
  class="relative inline-flex shrink-0 items-center justify-center overflow-hidden font-medium text-white select-none {square
    ? 'rounded-lg'
    : 'rounded-full'}"
  style:width="{size}px"
  style:height="{size}px"
  style:font-size="{Math.round(size * 0.42)}px"
  style:background="hsl({hue} 42% 32%)"
  data-avatar-state={status}
  aria-hidden="true"
>
  {[...name][0] ?? '贴'}
  {#if url && outcome !== false}
    {#key url}
      <img
        bind:this={imgEl}
        src={url}
        alt=""
        loading={shouldLoadEager ? 'eager' : 'lazy'}
        decoding="async"
        draggable="false"
        referrerpolicy="no-referrer"
        class="absolute inset-0 size-full object-cover transition-opacity {outcome ? 'opacity-100' : 'opacity-0'}"
        onload={() => (settled = { url, ok: true })}
        onerror={() => (settled = { url, ok: false })}
      />
    {/key}
  {/if}
</span>
