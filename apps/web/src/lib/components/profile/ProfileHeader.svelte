<script lang="ts">
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import Check from 'lucide-svelte/icons/check';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import Copy from 'lucide-svelte/icons/copy';
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import Mars from 'lucide-svelte/icons/mars';
  import MessageCircle from 'lucide-svelte/icons/message-circle';
  import Plus from 'lucide-svelte/icons/plus';
  import Venus from 'lucide-svelte/icons/venus';
  import X from 'lucide-svelte/icons/x';
  import { copyText } from '$lib/actions';
  import type { UserSeed } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { UserCard, UserLocalNote } from '$lib/types';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { countText, hasInvisibleNickname, levelTier } from '$lib/utils/format';
  import { noteColor } from '$lib/utils/labels';
  import Avatar from '../ui/Avatar.svelte';
  import Badge from '../ui/Badge.svelte';
  import State from '../ui/State.svelte';
  import { iconButton, plainPortrait, statButton, type ProfileRelationKind, type ProfileTab } from './profile-helpers';

  let {
    card,
    shownCard,
    seed,
    shownName,
    fallbackAvatar = '',
    shownIp,
    shownLevel,
    isSelf,
    showMod,
    isBawu,
    bannedCount,
    note,
    loading,
    error,
    scrolled,
    hasTrail,
    followState,
    followBusy,
    onStepBack,
    onClose,
    onOpenMore,
    onToggleFollow,
    onOpenChat,
    onSelectTab,
    onOpenRelations,
    onRefreshAll,
    onRetryLoad,
  }: {
    card: UserCard | null;
    shownCard: UserCard | null;
    seed: UserSeed | null;
    shownName: string;
    fallbackAvatar?: string;
    shownIp: string;
    shownLevel: number;
    isSelf: boolean;
    showMod: boolean;
    isBawu: boolean;
    bannedCount: number;
    note: UserLocalNote | null;
    loading: boolean;
    error: string | null;
    scrolled: boolean;
    hasTrail: boolean;
    followState: Record<string, boolean>;
    followBusy: Record<string, boolean>;
    onStepBack: () => void;
    onClose: () => void;
    onOpenMore: (event: MouseEvent) => void;
    onToggleFollow: (portraitOrUid: string, follow: boolean) => void;
    onOpenChat: () => void;
    onSelectTab: (tab: ProfileTab) => void;
    onOpenRelations: (kind: ProfileRelationKind) => void;
    onRefreshAll: () => void;
    onRetryLoad: () => void;
  } = $props();

  const hasValidTbAge = $derived(
    Boolean(
      shownCard?.tb_age &&
        Number.parseFloat(shownCard.tb_age) > 0 &&
        Number.parseFloat(shownCard.tb_age) < 50,
    ),
  );
  const followKey = $derived(card ? plainPortrait(card.portrait) : '');
  const followed = $derived(followKey ? (followState[followKey] ?? card?.is_followed ?? false) : false);
  const followLoading = $derived(followKey ? Boolean(followBusy[followKey]) : false);
</script>

<!-- 顶栏浮在头图上，往下滑后换成实底并显示昵称 -->
<header
  class="sticky top-0 z-20 flex items-center gap-1 border-b px-2 pt-[env(safe-area-inset-top,0px)] pr-[max(0.5rem,env(safe-area-inset-right,0px))] pl-[max(0.5rem,env(safe-area-inset-left,0px))] transition-colors {ui.shortViewport
    ? '-mb-[calc(2.5rem+env(safe-area-inset-top,0px))] min-h-10'
    : '-mb-[calc(3rem+env(safe-area-inset-top,0px))] min-h-12'} {scrolled
    ? 'border-line bg-panel'
    : 'border-transparent'}"
>
  {#if ui.mobile}
    <button type="button" class={iconButton} aria-label={hasTrail ? '返回上一位用户' : '关闭档案'} onclick={onStepBack}>
      <ArrowLeft size={20} />
    </button>
  {:else}
    <button type="button" class={iconButton} aria-label="关闭档案" title="关闭档案" onclick={onClose}>
      <X size={19} />
    </button>
    {#if hasTrail}
      <button type="button" class={iconButton} aria-label="返回上一位用户" title="返回上一位用户" onclick={onStepBack}>
        <ArrowLeft size={19} />
      </button>
    {/if}
  {/if}
  <span class="min-w-0 flex-1 truncate px-1 text-sm font-semibold text-ink">
    {scrolled ? shownName : ''}
  </span>
  <button
    type="button"
    class="{iconButton} {ui.assistantOpen ? 'bg-accent-soft text-accent-text' : ''}"
    aria-label="打开 AI 助手"
    title="打开 AI 助手"
    data-testid="profile-assistant-btn"
    onclick={() => (ui.assistantOpen = !ui.assistantOpen)}
  >
    <Sparkles size={19} />
  </button>
  <button type="button" class={iconButton} aria-label="更多操作" title="更多操作" disabled={!shownCard} onclick={onOpenMore}>
    <Ellipsis size={19} />
  </button>
</header>

<div
  class="{ui.shortViewport
    ? 'h-11'
    : 'h-28'} bg-[linear-gradient(120deg,#d6e4ff_0%,#e0dcff_55%,#efe3ff_100%)] dark:bg-[linear-gradient(120deg,#1a2a4a_0%,#25234a_55%,#302444_100%)]"
  aria-hidden="true"
></div>

<!-- 资料区 -->
<section class="px-4 {ui.shortViewport ? 'pb-1.5' : 'pb-3'}">
  <div class="flex {ui.shortViewport ? 'items-center pt-1.5' : 'items-end'} justify-between gap-2">
    <div class="relative z-[1] shrink-0 rounded-full bg-panel {ui.shortViewport ? 'p-0.5' : '-mt-10 p-1'}">
      <Avatar src={shownCard?.avatar_url || fallbackAvatar} name={shownName || '用户'} size={ui.shortViewport ? 44 : 76} />
    </div>
    {#if !isSelf && card}
      <div class="flex shrink-0 items-center gap-1.5 {ui.shortViewport ? 'pb-0' : 'pb-1'}">
        <button
          type="button"
          class="btn rounded-full max-md:px-2.5 {ui.shortViewport ? 'h-8 px-3 text-xs' : ''} {followed ? '' : 'btn-primary'}"
          disabled={followLoading || !followKey}
          onclick={() => onToggleFollow(followKey, !followed)}
        >
          {#if followed}<Check size={14} />已关注{:else}<Plus size={14} />关注{/if}
        </button>
        <button type="button" class="btn rounded-full max-md:px-2.5 {ui.shortViewport ? 'h-8 px-3 text-xs' : ''}" onclick={onOpenChat}><MessageCircle size={14} />私信</button>
      </div>
    {/if}
  </div>

  <div class="{ui.shortViewport ? 'mt-1' : 'mt-2'} flex flex-wrap items-center gap-1.5">
    <h3 class="min-w-0 truncate {ui.shortViewport ? 'text-base' : 'text-xl'} font-bold text-ink">
      {#if shownName}
        {shownName}
      {:else if loading}
        <span
          class="inline-block h-5 w-28 animate-pulse rounded-sm bg-sunken align-middle"
          aria-label="正在加载用户昵称"
          data-testid="profile-name-skeleton"
        ></span>
      {:else}
        用户档案
      {/if}
    </h3>
    {#if shownCard && hasInvisibleNickname(shownCard)}
      <span
        class="inline-flex h-5 shrink-0 items-center rounded-full bg-warn-soft px-2 text-[11px] leading-none font-medium whitespace-nowrap text-warn-text"
        data-testid="profile-invisible-name-badge">隐形昵称</span
      >
    {/if}
    {#if shownCard?.sex === 1}<Mars size={15} class="shrink-0 text-accent-text" aria-label="男" />
    {:else if shownCard?.sex === 2}<Venus size={15} class="shrink-0 text-danger-text" aria-label="女" />{/if}
    {#if shownCard?.is_svip || seed?.is_svip}<span class="svip-badge">SVIP</span>{/if}
    {#if shownLevel > 0}
      <span
        class="lv-diamond {levelTier(shownLevel)}"
        title="Lv.{shownLevel}"><span>{shownLevel}</span></span
      >
    {/if}
    {#if isBawu}<Badge tone="info">吧务</Badge>{/if}
    {#if bannedCount > 0 && showMod}<Badge tone="danger">{bannedCount} 个吧封禁中</Badge>{/if}
    {#if note?.is_whitelisted}<Badge tone="success">白名单</Badge>{/if}
    {#if note?.alias}
      <span class="inline-flex h-5 max-w-44 items-center gap-1 rounded-md bg-sunken px-1.5 text-xs text-ink-2">
        <span class="size-2 shrink-0 rounded-full" style:background={noteColor(note.color)}></span>
        <span class="truncate">{note.alias}</span>
      </span>
    {/if}
    {#each note?.tags ?? [] as tag, __i (uniqueKey(tag, __i))}<Badge>{tag}</Badge>{/each}
  </div>

  {#if shownCard}
    <div class="mt-1 flex flex-wrap items-center gap-x-1.5 gap-y-1 text-xs text-ink-3">
      {#if shownCard.tieba_uid > 0}
        {const uid = $derived(String(shownCard.tieba_uid))}
        <button
          type="button"
          class="inline-flex min-h-7 items-center gap-1 tabular-nums hover:text-ink max-md:min-h-9 pointer-coarse:min-h-9"
          aria-label="复制 ID {uid}"
          onclick={() => void copyText(uid, 'ID 已复制')}>ID {uid}<Copy size={11} /></button
        >
      {/if}
      {#if hasValidTbAge}
        {#if shownCard.tieba_uid > 0}<span aria-hidden="true">·</span>{/if}<span>吧龄 {shownCard.tb_age}年</span>
      {/if}
      {#if shownIp}
        {#if shownCard.tieba_uid > 0 || hasValidTbAge}<span aria-hidden="true">·</span>{/if}<span>IP属地 {shownIp}</span>
      {/if}
      <button
        type="button"
        class="ml-auto inline-flex min-h-6 shrink-0 items-center gap-0.5 text-xs text-ink-2 transition-colors hover:text-accent-text pointer-coarse:min-h-9"
        data-testid="profile-basic-info-btn"
        onclick={() => (ui.profileBasicInfoOpen = true)}
      >
        <span>{isSelf ? '关于我' : '关于Ta'}</span>
        <ChevronRight size={13} />
      </button>
    </div>
    {#if shownCard.intro}<p class="read {ui.shortViewport ? 'mt-0.5 line-clamp-1 text-xs! leading-snug!' : 'mt-1.5 text-sm! leading-relaxed!'} text-ink-2">{shownCard.intro}</p>{/if}
  {/if}

  {#if card}
    <div class="{ui.shortViewport ? 'mt-1 gap-x-4' : 'mt-2 gap-x-5'} flex flex-wrap items-center text-xs" data-testid="profile-stats">
      {#if card.total_agree_num > 0}
        <span class="inline-flex items-center gap-1 text-ink-3">
          <b class="{ui.shortViewport ? 'text-sm' : 'text-base'} font-semibold text-ink tabular-nums">{countText(card.total_agree_num)}</b> 获赞
        </span>
      {/if}
      {#each [['follows', card.follow_num, '关注'], ['fans', card.fan_num, '粉丝'], ['posts', card.post_num, '贴子']] as const as [key, count, label] (key)}
        <button
          type="button"
          class={statButton}
          data-testid="profile-stat-{key}"
          onclick={() => (key === 'posts' ? onSelectTab('posts') : onOpenRelations(key))}
        >
          <b class="{ui.shortViewport ? 'text-sm' : 'text-base'} font-semibold text-ink tabular-nums">{countText(count)}</b> {label}
        </button>
      {/each}
    </div>
  {:else if loading}
    <div class="skeleton mt-3 h-5 w-52 rounded-sm" aria-hidden="true"></div>
  {/if}
</section>

{#if error && !loading}
  {#if shownCard}
    <p class="mx-4 mb-3 flex items-center gap-2 rounded-lg bg-warn-soft px-3 py-2 text-xs text-warn-text">
      <span class="min-w-0 flex-1">资料没有更新成功：{error}</span>
      <button type="button" class="shrink-0 underline pointer-coarse:min-h-9" onclick={onRefreshAll}>重试</button>
    </p>
  {:else}
    <State title="资料加载失败" text={error} retry={onRetryLoad} />
  {/if}
{/if}
