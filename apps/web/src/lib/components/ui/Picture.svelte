<script lang="ts">
  import { untrack } from 'svelte';
  import ImageOff from 'lucide-svelte/icons/image-off';
  import { imageUrl } from '$lib/utils/links';

  interface Props {
    src: string;
    alt?: string;
    width?: number | null;
    height?: number | null;
    /** 铺满父容器裁切显示；否则按原比例显示 */
    cover?: boolean;
    /** 加载失败状态交给外层，点图时外层据此决定重试还是放大 */
    failed?: boolean;
    /** 单图最大显示高度（px）；传 null 表示不限高（原图比例） */
    maxHeight?: number | null;
    /** 首屏主图设为 true，避免从预览切换到原图/主楼时延迟解码或闪白 */
    eager?: boolean;
  }
  let {
    src,
    alt = '',
    width = null,
    height = null,
    cover = false,
    failed = $bindable(false),
    maxHeight = 420,
    eager = false,
  }: Props = $props();

  const url = $derived(imageUrl(src));
  let settled = $state<{ url: string; ok: boolean } | null>(null);
  let lastLoadedUrl = $state('');
  let imgEl = $state<HTMLImageElement | null>(null);
  const loaded = $derived(settled?.url === url && settled.ok);
  const underlayUrl = $derived(!loaded && lastLoadedUrl && lastLoadedUrl !== url ? lastLoadedUrl : '');
  const sized = $derived(!!width && !!height);
  /** 先按最终尺寸占位，图片加载完楼层不会跳动 */
  const frame = $derived.by(() => {
    if (!sized) return '';
    if (maxHeight === null) return `width:${Math.round(width!)}px;aspect-ratio:${width}/${height}`;
    return `width:${Math.round(Math.min(width!, (maxHeight * width!) / height!))}px;aspect-ratio:${width}/${height}`;
  });

  $effect(() => {
    const currentUrl = url;
    const el = imgEl;
    untrack(() => {
      if (settled && settled.url !== currentUrl) {
        failed = false;
        settled = null;
      }
      if (
        el &&
        el.complete &&
        el.naturalWidth > 0 &&
        currentUrl &&
        el.getAttribute('src') === currentUrl &&
        (settled?.url !== currentUrl || !settled.ok)
      ) {
        settled = { url: currentUrl, ok: true };
        if (lastLoadedUrl !== currentUrl) lastLoadedUrl = currentUrl;
        if (failed) failed = false;
      }
    });
  });
</script>

{#if failed || !url}
  <span
    class="flex flex-col items-center justify-center gap-1.5 text-center text-xs text-ink-3 {cover ? 'size-full p-1' : 'h-32 w-60 max-w-full'}"
    data-image-state="failed"
  >
    <ImageOff size={18} />
    <span>{cover ? '加载失败' : '图片加载失败'}</span>
    {#if !cover}<span class="text-accent-text">点击重试</span>{/if}
  </span>
{:else}
  <span
    class="relative block max-w-full overflow-hidden {cover ? 'size-full' : ''} {!loaded && !sized && !cover && !underlayUrl ? 'min-h-32 min-w-48' : ''}"
    style={cover ? '' : frame}
  >
    {#if underlayUrl}
      <img
        src={underlayUrl}
        alt=""
        aria-hidden="true"
        decoding="sync"
        draggable="false"
        referrerpolicy="no-referrer"
        class="pointer-events-none absolute inset-0 block size-full {cover ? 'object-cover' : 'object-contain'}"
      />
    {/if}
    <img
      bind:this={imgEl}
      src={url}
      {alt}
      loading={eager ? 'eager' : 'lazy'}
      decoding={eager ? 'sync' : 'async'}
      draggable="false"
      referrerpolicy="no-referrer"
      data-image-state={loaded || underlayUrl ? 'loaded' : 'loading'}
      style:max-height={!cover && !sized && maxHeight !== null ? `${maxHeight}px` : undefined}
      class="relative block transition-opacity {loaded ? 'opacity-100' : 'opacity-0'} {cover
        ? 'size-full object-cover'
        : sized
          ? 'size-full object-contain'
          : 'h-auto w-auto max-w-full object-contain'}"
      onload={() => {
        settled = { url, ok: true };
        lastLoadedUrl = url;
        failed = false;
      }}
      onerror={() => {
        settled = { url, ok: false };
        if (!underlayUrl) failed = true;
      }}
    />
  </span>
{/if}
