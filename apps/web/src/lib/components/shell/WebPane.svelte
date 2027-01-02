<script lang="ts">
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import ArrowRight from 'lucide-svelte/icons/arrow-right';
  import Camera from 'lucide-svelte/icons/camera';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import RotateCw from 'lucide-svelte/icons/rotate-cw';
  import UserRound from 'lucide-svelte/icons/user-round';
  import { captureWebTab } from '$lib/desktop-events';
  import { desktop, webSpaceOf } from '$lib/desktop-bridge';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace, type WebTab } from '$lib/stores/workspace.svelte';
  import { displayName } from '$lib/utils/format';
  import { safeHttpUrl } from '$lib/utils/links';
  import { openMenu } from '../ui/Menu.svelte';

  let { tab }: { tab: WebTab } = $props();
  let area: HTMLElement;
  let capturing = $state(false);

  const live = $derived(workspace.liveWeb?.id === tab.id);
  const account = $derived(data.accounts.value.find((a) => webSpaceOf(a) === tab.accountKey));

  // 真实网页由桌面壳画在这块区域之上，位置只以这里测得的为准（不监听 sidebarDrawerOpen，避免悬浮抽屉触发重排）
  $effect(() => {
    if (!live) return;
    void [workspace.left, workspace.right, workspace.ratio, ui.width, ui.height, ui.sidebarMode, ui.sidebarPinnedActive];
    const measure = () => {
      const { x, y, width, height } = area.getBoundingClientRect();
      workspace.webRect = { x, y, width, height };
    };
    const observer = new ResizeObserver(measure);
    observer.observe(area);
    const frame = requestAnimationFrame(measure);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  });

  function go(raw: string) {
    const text = raw.trim();
    const url = safeHttpUrl(/^[a-z]+:/i.test(text) ? text : `https://${text}`);
    if (url) desktop.navigate(tab.webId, { type: 'url', url });
    else ui.toast('请输入完整网址', 'danger');
  }

  async function capture() {
    capturing = true;
    await captureWebTab(tab.webId);
    capturing = false;
  }
</script>

<div class="flex h-full flex-col">
  <div class="flex h-11 shrink-0 items-center gap-1 border-b border-line px-2">
    <button class="btn btn-quiet btn-icon" aria-label="后退" disabled={!tab.canGoBack} onclick={() => desktop.navigate(tab.webId, { type: 'back' })}><ArrowLeft size={16} /></button>
    <button class="btn btn-quiet btn-icon" aria-label="前进" disabled={!tab.canGoForward} onclick={() => desktop.navigate(tab.webId, { type: 'forward' })}><ArrowRight size={16} /></button>
    <button class="btn btn-quiet btn-icon" aria-label="刷新" onclick={() => desktop.navigate(tab.webId, { type: 'reload' })}><RotateCw size={15} /></button>
    <form
      class="min-w-0 flex-1"
      onsubmit={(e) => {
        e.preventDefault();
        go(String(new FormData(e.currentTarget).get('url') ?? ''));
      }}
    >
      <input class="field bg-sunken" name="url" value={tab.url} aria-label="网址" spellcheck="false" onfocus={(e) => e.currentTarget.select()} />
    </form>
    <button
      class="btn btn-quiet max-w-40"
      title="换个账号打开这个网页"
      onclick={(e) =>
        openMenu(
          e,
          data.accounts.value.map((a) => ({
            label: a.label || displayName(a),
            hint: webSpaceOf(a) === tab.accountKey ? '当前' : undefined,
            disabled: webSpaceOf(a) === tab.accountKey,
            run: () => workspace.openWeb(tab.url, webSpaceOf(a), tab.title),
          })),
        )}><UserRound size={15} /><span class="truncate">{account ? account.label || displayName(account) : '换账号打开'}</span></button
    >
    <button class="btn btn-quiet" disabled={capturing || !tab.ready} onclick={capture} title="把整个网页存成一张长图">
      {#if capturing}<LoaderCircle size={15} class="animate-spin" />{:else}<Camera size={15} />{/if}长图取证
    </button>
  </div>
  <div bind:this={area} class="relative min-h-0 flex-1 bg-sunken">
    {#if live && workspace.webSnapshot}
      <img src={workspace.webSnapshot} alt="" referrerpolicy="no-referrer" onerror={() => (workspace.webSnapshot = null)} class="size-full object-cover object-top-left" />
    {:else if tab.ready && !live}
      <button class="flex size-full items-center justify-center text-sm text-ink-2" onclick={() => workspace.activate(tab.id)}>点这里继续看「{tab.title}」</button>
    {:else if !tab.ready}
      <div class="flex size-full items-center justify-center text-sm text-ink-3">{tab.loading ? '正在打开网页…' : tab.title}</div>
    {/if}
  </div>
</div>
