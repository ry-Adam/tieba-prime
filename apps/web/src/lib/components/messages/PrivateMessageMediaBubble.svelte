<script lang="ts">
  import ExternalLink from 'lucide-svelte/icons/external-link';
  import FileText from 'lucide-svelte/icons/file-text';
  import ImageOff from 'lucide-svelte/icons/image-off';
  import Mic from 'lucide-svelte/icons/mic';
  import Play from 'lucide-svelte/icons/play';
  import RotateCw from 'lucide-svelte/icons/rotate-cw';
  import { openForumByName, openHref } from '$lib/actions';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { PrivateMessageItem } from '$lib/types';
  import { noticeImageProxyUrl, safeHttpUrl } from '$lib/utils/links';
  import {
    formatMediaDuration,
    privateMessageAspectStyle,
    privateMessageImageUrls,
    resolvePrivateMessageKind,
  } from '$lib/utils/private-messages';
  import RichText from '$lib/components/browse/RichText.svelte';

  let {
    message,
    allImageUrls = [],
  }: {
    message: PrivateMessageItem;
    /** 当前会话中所有可预览原图 URL，用于灯箱左右切换 */
    allImageUrls?: string[];
  } = $props();

  const kind = $derived(resolvePrivateMessageKind(message));
  const imgPair = $derived(privateMessageImageUrls(message));
  const thumbSrc = $derived(noticeImageProxyUrl(imgPair.thumbUrl));
  const fullSrc = $derived(noticeImageProxyUrl(imgPair.fullUrl));
  const aspectStyle = $derived(
    kind === 'sticker'
      ? ''
      : privateMessageAspectStyle(message.media, 220, 280),
  );
  const safeVideoUrl = $derived(
    message.media?.url ? safeHttpUrl(message.media.url) : null,
  );
  const safeAudioUrl = $derived(
    message.media?.url ? safeHttpUrl(message.media.url) : null,
  );
  const safeShareUrl = $derived(
    message.media?.url ? safeHttpUrl(message.media.url) : null,
  );

  let loadFailed = $state(false);
  let loaded = $state(false);
  let retryNonce = $state(0);

  const effectiveThumbSrc = $derived(
    thumbSrc && retryNonce > 0
      ? `${thumbSrc}${thumbSrc.includes('?') ? '&' : '?'}_r=${retryNonce}`
      : thumbSrc,
  );

  function retryImage() {
    loadFailed = false;
    loaded = false;
    retryNonce += 1;
  }

  function openLightbox() {
    const target = fullSrc || thumbSrc;
    if (!target) return;
    const list = allImageUrls.length > 0 ? allImageUrls : [target];
    const idx = Math.max(0, list.indexOf(target));
    ui.lightbox = { images: list, index: idx };
  }

  function openShareCard() {
    const media = message.media;
    if (media?.tid && media.tid > 0) {
      workspace.openThread({
        tid: media.tid,
        fid: media.fid ?? undefined,
        title: media.title || '帖子详情',
      });
      return;
    }
    if (media?.forum_name) {
      if (media.fid && media.fid > 0) {
        workspace.openForum(media.fid, media.forum_name);
      } else {
        openForumByName(media.forum_name);
      }
      return;
    }
    if (safeShareUrl) {
      openHref(safeShareUrl);
    }
  }
</script>

{#if kind === 'image'}
  <div class="flex flex-col gap-1.5" data-testid="pm-media-image">
    {#if loadFailed || !effectiveThumbSrc}
      <button
        type="button"
        class="flex h-28 w-44 max-w-full flex-col items-center justify-center gap-1.5 rounded-xl border border-line bg-sunken/70 px-3 text-xs text-ink-3 transition-colors hover:bg-hover"
        onclick={retryImage}
        data-testid="pm-image-fallback"
      >
        <ImageOff size={18} />
        <span>图片加载失败</span>
        <span class="inline-flex items-center gap-1 text-[11px] text-accent-text">
          <RotateCw size={11} />点击重试
        </span>
      </button>
    {:else}
      <button
        type="button"
        class="relative block max-h-[280px] max-w-[220px] overflow-hidden rounded-xl border border-line/70 bg-sunken/60 p-0 text-left transition-opacity hover:opacity-95 focus-visible:outline-2 focus-visible:outline-accent"
        style={aspectStyle || undefined}
        onclick={openLightbox}
        aria-label="查看大图"
        data-testid="pm-image-button"
      >
        {#if !loaded}
          <span class="absolute inset-0 animate-pulse bg-sunken" aria-hidden="true"></span>
        {/if}
        <img
          src={effectiveThumbSrc}
          alt={message.media?.summary || '私信图片'}
          loading="lazy"
          decoding="async"
          draggable="false"
          class="block max-h-[280px] max-w-[220px] rounded-xl object-cover transition-opacity duration-150 {aspectStyle ? 'size-full' : 'h-auto w-auto'} {loaded ? 'opacity-100' : 'opacity-0'}"
          onload={() => (loaded = true)}
          onerror={() => {
            loaded = false;
            loadFailed = true;
          }}
        />
      </button>
    {/if}
    {#if message.media?.summary}
      <div
        class="rounded-2xl px-3.5 py-2 text-sm leading-relaxed {message.is_self
          ? 'bg-accent text-white'
          : 'bg-sunken text-ink'}"
      >
        <RichText text={message.media.summary} linkify={!message.is_self} />
      </div>
    {/if}
  </div>
{:else if kind === 'sticker'}
  <div class="inline-flex flex-col items-start gap-1" data-testid="pm-media-sticker">
    {#if loadFailed || !effectiveThumbSrc}
      <button
        type="button"
        class="flex size-24 flex-col items-center justify-center gap-1 rounded-xl border border-line bg-sunken/50 text-[11px] text-ink-3 hover:bg-hover"
        onclick={retryImage}
      >
        <ImageOff size={16} />
        <span>{message.media?.label || '[表情]'}</span>
      </button>
    {:else}
      <img
        src={effectiveThumbSrc}
        alt={message.media?.label || '贴纸表情'}
        loading="lazy"
        decoding="async"
        draggable="false"
        class="h-auto max-h-[120px] w-auto max-w-[120px] rounded-lg object-contain"
        onerror={() => (loadFailed = true)}
      />
    {/if}
  </div>
{:else if kind === 'thread_share'}
  <button
    type="button"
    class="flex w-64 max-w-full items-start gap-2.5 rounded-xl border border-line bg-panel p-2.5 text-left transition-colors hover:bg-hover"
    onclick={openShareCard}
    data-testid="pm-media-share"
  >
    {#if effectiveThumbSrc && !loadFailed}
      <img
        src={effectiveThumbSrc}
        alt=""
        loading="lazy"
        class="size-14 shrink-0 rounded-lg bg-sunken object-cover"
        onerror={() => (loadFailed = true)}
      />
    {:else}
      <span class="flex size-14 shrink-0 items-center justify-center rounded-lg bg-sunken text-ink-3">
        <FileText size={20} />
      </span>
    {/if}
    <div class="min-w-0 flex-1 space-y-1">
      <div class="line-clamp-2 text-xs font-medium leading-snug text-ink">
        {message.media?.title || message.content || '贴吧分享'}
      </div>
      {#if message.media?.summary}
        <div class="line-clamp-1 text-[11px] text-ink-3">{message.media.summary}</div>
      {/if}
      {#if message.media?.forum_name}
        <div class="inline-flex items-center gap-1 rounded-sm bg-sunken px-1.5 py-0.5 text-[10px] text-ink-2">
          {message.media.forum_name.replace(/吧$/, '')}吧
        </div>
      {/if}
    </div>
  </button>
{:else if kind === 'voice'}
  <div
    class="inline-flex items-center gap-2 rounded-2xl px-3.5 py-2 text-xs {message.is_self
      ? 'bg-accent text-white'
      : 'bg-sunken text-ink'}"
    data-testid="pm-media-voice"
  >
    <Mic size={14} class="shrink-0" />
    <span>语音消息</span>
    {#if message.media?.duration_sec}
      <span class="tabular-nums opacity-85">{formatMediaDuration(message.media.duration_sec)}</span>
    {/if}
    {#if safeAudioUrl}
      <button
        type="button"
        class="inline-flex items-center gap-0.5 underline underline-offset-2 opacity-90 hover:opacity-100"
        onclick={() => openHref(safeAudioUrl)}
      >
        播放
      </button>
    {/if}
  </div>
{:else if kind === 'video'}
  <div
    class="w-56 max-w-full overflow-hidden rounded-xl border border-line bg-sunken/70"
    data-testid="pm-media-video"
  >
    {#if effectiveThumbSrc && !loadFailed}
      <div class="relative aspect-video w-full bg-black/80">
        <img
          src={effectiveThumbSrc}
          alt={message.media?.title || '视频封面'}
          loading="lazy"
          class="size-full object-cover opacity-90"
          onerror={() => (loadFailed = true)}
        />
        <span class="absolute inset-0 flex items-center justify-center">
          <span class="flex size-9 items-center justify-center rounded-full bg-black/55 text-white">
            <Play size={16} class="ml-0.5" />
          </span>
        </span>
        {#if message.media?.duration_sec}
          <span class="absolute right-1.5 bottom-1.5 rounded-sm bg-black/65 px-1.5 py-0.5 text-[10px] text-white tabular-nums">
            {formatMediaDuration(message.media.duration_sec)}
          </span>
        {/if}
      </div>
    {:else}
      <div class="flex items-center gap-2 px-3 py-2.5 text-xs text-ink-2">
        <Play size={14} class="shrink-0 text-ink-3" />
        <span>视频消息</span>
        {#if message.media?.duration_sec}
          <span class="tabular-nums text-ink-3">{formatMediaDuration(message.media.duration_sec)}</span>
        {/if}
      </div>
    {/if}
    {#if safeVideoUrl}
      <button
        type="button"
        class="flex w-full items-center justify-between gap-2 border-t border-line bg-panel px-3 py-1.5 text-[11px] text-accent-text hover:bg-hover"
        onclick={() => openHref(safeVideoUrl)}
      >
        <span class="truncate">{message.media?.title || '打开视频'}</span>
        <ExternalLink size={12} class="shrink-0" />
      </button>
    {/if}
  </div>
{:else if kind === 'unknown'}
  <div
    class="rounded-2xl border border-line bg-sunken/60 px-3 py-1.5 text-xs text-ink-3"
    data-testid="pm-media-unknown"
  >
    {message.content && message.content !== '[暂不支持的消息类型]' ? message.content : '[卡片/系统消息]'}
  </div>
{:else}
  <div
    class="rounded-2xl px-3.5 py-2 text-sm leading-relaxed whitespace-pre-wrap break-words {message.is_self
      ? 'bg-accent text-white'
      : 'bg-sunken text-ink'}"
  >
    <RichText text={message.content} linkify={!message.is_self} />
  </div>
{/if}
