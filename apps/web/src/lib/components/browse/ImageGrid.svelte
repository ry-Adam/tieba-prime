<script lang="ts">
  import Play from 'lucide-svelte/icons/play';
  import { readingPrefs } from '$lib/stores/prefs.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { MediaItem } from '$lib/types';
  import Picture from '../ui/Picture.svelte';

  const VIDEO_COVER_RE = /(?:^|[/?._-])(movideo|vcover|video_cover|playbill)(?:[/?._-]|$)|\.(mp4|m3u8|webm)(\?|$)/i;

  let {
    images,
    compact = false,
    eager = false,
    isVideo = false,
  }: { images: MediaItem[]; compact?: boolean; eager?: boolean; isVideo?: boolean } = $props();
  const usable = $derived(images.filter((m) => m.thumb_url || m.origin_url));
  const shown = $derived(compact ? usable.slice(0, 3) : usable);
  const rest = $derived(usable.length - shown.length);
  const videoOverlay = $derived(
    isVideo || shown.some((m) => VIDEO_COVER_RE.test(m.thumb_url || '') || VIDEO_COVER_RE.test(m.origin_url || '')),
  );
  /** 帖子里只有一张图时按原比例展示，多张排成整齐的格子 */
  const single = $derived(!compact && shown.length === 1);
  const gridCols = $derived(
    shown.length === 1
      ? 'grid-cols-1 max-w-[320px] max-md:max-w-[260px]'
      : shown.length === 2 || shown.length === 4
        ? 'grid-cols-2'
        : 'grid-cols-3',
  );
  let failed = $state<Record<number, boolean>>({});

  function open(index: number) {
    // 没加载出来的图先重试，成功后再点才放大
    if (failed[index]) failed[index] = false;
    else
      ui.lightbox = {
        images: usable.map((m) => m.origin_url || m.thumb_url),
        thumbs: usable.map((m) => m.thumb_url || m.origin_url),
        index,
      };
  }
  const maxHeight = $derived(compact ? 180 : readingPrefs.imageMaxHeight);
  const multiMaxWidth = $derived(
    compact
      ? 'mt-1.5 max-w-[380px]'
      : readingPrefs.imageSize === 'compact'
        ? 'mt-2 max-w-[380px]'
        : readingPrefs.imageSize === 'full'
          ? 'mt-2 max-w-full'
          : 'mt-2 max-w-[540px]',
  );
  const label = (index: number) => (failed[index] ? `重新加载第 ${index + 1} 张图` : compact ? `查看第 ${index + 1} 张图` : `放大第 ${index + 1} 张图`);
</script>

{#if single}
  <button
    class="relative mt-2 block w-fit max-w-full overflow-hidden rounded-lg border border-black/10 bg-sunken leading-none whitespace-normal dark:border-white/10"
    aria-label={label(0)}
    onclick={() => open(0)}
  >
    <Picture
      src={shown[0].thumb_url || shown[0].origin_url}
      width={shown[0].width}
      height={shown[0].height}
      {maxHeight}
      {eager}
      bind:failed={() => failed[0] ?? false, (v) => (failed[0] = v)}
    />
    {#if videoOverlay}
      <span class="pointer-events-none absolute inset-0 flex items-center justify-center" aria-hidden="true">
        <span class="flex size-11 items-center justify-center rounded-full bg-black/55 text-white ring-1 ring-white/25 backdrop-blur-xs">
          <Play size={18} class="translate-x-0.5" fill="currentColor" />
        </span>
      </span>
    {/if}
  </button>
{:else if shown.length}
  <div class="@container min-w-0 w-full leading-none whitespace-normal {multiMaxWidth}">
    <div class="grid min-w-0 w-full gap-1.5 {gridCols}">
      {#each shown as image, i (i)}
        <button
          class="relative aspect-4/3 min-w-0 w-full overflow-hidden rounded-lg border border-black/10 bg-sunken leading-none whitespace-normal dark:border-white/10 {compact ? 'z-10' : ''}"
          aria-label={label(i)}
          onclick={() => open(i)}
        >
          <Picture cover {eager} src={image.thumb_url || image.origin_url} bind:failed={() => failed[i] ?? false, (v) => (failed[i] = v)} />
          {#if videoOverlay && i === 0 && shown.length === 1}
            <span class="pointer-events-none absolute inset-0 flex items-center justify-center" aria-hidden="true">
              <span class="flex size-9 items-center justify-center rounded-full bg-black/55 text-white ring-1 ring-white/25 backdrop-blur-xs">
                <Play size={15} class="translate-x-0.5" fill="currentColor" />
              </span>
            </span>
          {/if}
          {#if rest > 0 && i === shown.length - 1}
            <span class="absolute right-1.5 bottom-1.5 rounded-md bg-black/60 px-1.5 text-xs text-white tabular-nums">+{rest}</span>
          {/if}
        </button>
      {/each}
    </div>
  </div>
{/if}
