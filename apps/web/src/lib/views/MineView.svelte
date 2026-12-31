<script lang="ts">
  import { untrack } from 'svelte';
  import Bookmark from 'lucide-svelte/icons/bookmark';
  import ChevronRight from 'lucide-svelte/icons/chevron-right';
  import History from 'lucide-svelte/icons/history';
  import LogIn from 'lucide-svelte/icons/log-in';
  import Moon from 'lucide-svelte/icons/moon';
  import Settings from 'lucide-svelte/icons/settings';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import Sun from 'lucide-svelte/icons/sun';
  import { api } from '$lib/api';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import Switch from '$lib/components/ui/Switch.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { updateStore } from '$lib/stores/update.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { UserCard } from '$lib/types';
  import { countText } from '$lib/utils/format';
  import type { IconType } from '$lib/utils/icon';

  type ProfileTab = NonNullable<typeof ui.profileInitialTab>;

  const initialMe = swrCache.getMeProfile();
  let me = $state<UserCard | null>(initialMe);
  let seq = 0;

  const account = $derived(data.defaultAccount);
  const isDark = $derived(ui.resolvedTheme === 'dark');

  const meDisplayName = $derived.by(() => {
    if (me?.nick_name) return me.nick_name;
    if (me?.user_name) return me.user_name;
    if (account?.nick_name) return account.nick_name;
    if (account?.user_name) return account.user_name;
    if (account?.label) return account.label;
    return '未登录';
  });

  const meAvatar = $derived(me?.avatar_url || account?.avatar_url || '');
  const meIsSvip = $derived(Boolean(me?.is_svip ?? account?.is_svip));
  const meIntro = $derived(me?.intro?.trim() ?? '');
  const mePortrait = $derived(me?.portrait || account?.portrait || '');

  const followCount = $derived(me?.follow_num ?? 0);
  const fanCount = $derived(me?.fan_num ?? 0);
  const forumCount = $derived(
    me?.like_forum_num && me.like_forum_num > 0
      ? me.like_forum_num
      : data.signForums?.forums.length || data.forums.value.length,
  );
  const postCount = $derived(me?.post_num ?? 0);
  const visible = $derived(workspace.sideOf('page:mine') !== null);
  const hasStats = $derived(me !== null);
  async function loadMe() {
    if (!account) {
      me = null;
      return;
    }
    const mine = ++seq;
    const cached = swrCache.getMeProfile();
    if (cached) me = cached;
    try {
      const fresh = await api.getMeProfile(account.id);
      if (mine !== seq) return;
      if (fresh) {
        me = fresh;
        swrCache.setMeProfile(fresh);
      }
    } catch {
      // 静默降级：保留缓存或账号基础资料
    }
  }

  let loadedFor = '';
  let lastLoadAt = 0;
  $effect(() => {
    const accountId = account?.id ?? '';
    const shown = visible;
    untrack(() => {
      if (shown && account && (accountId !== loadedFor || Date.now() - lastLoadAt >= 30_000)) {
        loadedFor = accountId;
        lastLoadAt = Date.now();
        void loadMe();
      }
      // 不可见或未登录时也要响应账号变化，切回「我的」立刻重新拉取
      if (accountId !== loadedFor && !shown) loadedFor = '';
    });
  });

  function openOwnProfile(initialTab: ProfileTab = 'posts') {
    if (!account) {
      ui.openLogin();
      return;
    }
    if (mePortrait) {
      data.seedUser({
        portrait: mePortrait,
        nick_name: meDisplayName,
        user_name: me?.user_name || account.user_name,
        avatar_url: meAvatar,
        is_svip: meIsSvip,
      });
    }
    const meKey = mePortrait || account.user_name || meDisplayName;
    ui.openProfile(meKey, { initialTab });
  }

  const stats = $derived<Array<{ tab: ProfileTab; label: string; count: number }>>([
    { tab: 'follows', label: '关注', count: followCount },
    { tab: 'fans', label: '粉丝', count: fanCount },
    { tab: 'forums', label: '关注的吧', count: forumCount },
    { tab: 'posts', label: '贴子', count: postCount },
  ]);
</script>

{#snippet entry(label: string, Icon: IconType, tone: string, run: () => void, testId: string, showDot = false)}
  <button
    type="button"
    class="flex w-full items-center gap-3 px-4 py-3.5 text-left transition-colors hover:bg-hover"
    data-testid={testId}
    onclick={run}
  >
    <span class="flex size-8 shrink-0 items-center justify-center rounded-lg {tone}"><Icon size={16} /></span>
    <span class="min-w-0 flex-1 text-sm font-medium text-ink">{label}</span>
    {#if showDot}
      <span class="size-2 shrink-0 rounded-full bg-danger" aria-label="发现新版本"></span>
    {/if}
    <ChevronRight size={16} class="shrink-0 text-ink-3" />
  </button>
{/snippet}

<PullToRefresh class="scroll-y h-full bg-bg max-md:bg-bg" onRefresh={async () => { await Promise.all([data.accounts.load(), data.forums.load()]); }}>
  <div class="mx-auto max-w-[720px] space-y-3.5 px-4 pt-4 pb-10 max-md:px-3 max-md:pt-3 max-md:pb-6">
    <!-- 顶部个人资料卡 -->
    <section class="overflow-hidden rounded-2xl border border-line bg-panel">
      {#if account}
        <button
          type="button"
          class="flex w-full items-start gap-3.5 p-4 text-left transition-colors hover:bg-hover"
          data-testid="mine-profile-card"
          onclick={() => openOwnProfile('posts')}
        >
          <Avatar src={meAvatar} name={meDisplayName} seed={mePortrait || account.id} size={56} eager />
          <div class="min-w-0 flex-1">
            <div class="flex items-center justify-between gap-2">
              <div class="flex min-w-0 flex-wrap items-center gap-1.5">
                <span class="truncate text-lg font-semibold text-ink">{meDisplayName}</span>
                {#if meIsSvip}
                  <span class="svip-badge" data-testid="mine-svip-badge">SVIP</span>
                {/if}
              </div>
              <span class="flex shrink-0 items-center gap-0.5 text-xs whitespace-nowrap text-ink-3">查看主页<ChevronRight size={15} /></span>
            </div>
            {#if meIntro}<p class="mt-1.5 line-clamp-2 text-xs leading-relaxed text-ink-3">{meIntro}</p>{/if}
          </div>
        </button>

        <!-- 四项统计，各自直达主页对应分页 -->
        <div class="grid grid-cols-4 divide-x divide-line border-t border-line" aria-label="账号数据" data-testid="mine-stats-bar">
          {#each stats as item (item.tab)}
            <button
              type="button"
              class="flex flex-col items-center gap-0.5 py-3 text-center transition-colors hover:bg-hover"
              onclick={() => openOwnProfile(item.tab)}
            >
              <span class="text-base font-semibold text-ink tabular-nums">{hasStats ? countText(item.count) : '—'}</span>
              <span class="text-[11px] text-ink-3">{item.label}</span>
            </button>
          {/each}
        </div>
      {:else}
        <div class="flex items-center gap-3.5 p-4">
          <Avatar src="" name="贴" seed="guest" size={54} />
          <div class="min-w-0 flex-1">
            <p class="text-base font-semibold text-ink">登录贴吧账号</p>
          </div>
          <button
            type="button"
            class="btn btn-primary h-9 shrink-0 px-3.5 text-xs"
            onclick={() => ui.openLogin()}
          >
            <LogIn size={14} />立即登录
          </button>
        </div>
      {/if}
    </section>

    <!-- 个人功能列表 -->
    <section class="overflow-hidden rounded-2xl border border-line bg-panel divide-y divide-line">
      {@render entry('我的收藏', Bookmark, 'bg-accent-soft text-accent-text', () => workspace.openPage('bookmarks'), 'mine-open-bookmarks')}
      {@render entry('浏览历史', History, 'bg-sunken text-ink-2', () => workspace.openPage('history'), 'mine-open-history')}

      <!-- 夜间模式（右侧一键开关） -->
      <div class="flex items-center justify-between gap-3 px-4 py-3">
        <div class="flex min-w-0 items-center gap-3">
          <span class="flex size-8 shrink-0 items-center justify-center rounded-lg bg-sunken text-ink-2">
            {#if isDark}<Moon size={16} />{:else}<Sun size={16} />{/if}
          </span>
          <p class="min-w-0 text-sm font-medium text-ink">夜间模式</p>
        </div>
        <Switch
          checked={isDark}
          label="夜间模式"
          onchange={(on) => ui.setTheme(on ? 'dark' : 'light')}
        />
      </div>

      {@render entry('账号与设置', Settings, 'bg-sunken text-ink-2', () => workspace.openPage('settings'), 'mine-open-settings', updateStore.hasActiveUpdate)}
    </section>

    {#if data.showModTools}
      <section class="overflow-hidden rounded-2xl border border-line bg-panel">
        <button
          type="button"
          class="flex w-full items-center gap-3 px-4 py-3 text-left transition-colors hover:bg-hover"
          data-testid="mine-open-modhub"
          onclick={() => workspace.openPage('modhub')}
        >
          <span class="flex size-8 shrink-0 items-center justify-center rounded-lg bg-sunken text-ink-2"><ShieldCheck size={16} /></span>
          <span class="min-w-0 flex-1 truncate text-sm font-medium text-ink">吧务工作台</span>
          {#if data.managed.length}<span class="shrink-0 text-xs text-ink-3 tabular-nums">管理 {data.managed.length} 个吧</span>{/if}
          <ChevronRight size={16} class="shrink-0 text-ink-3" />
        </button>
      </section>
    {/if}
  </div>
</PullToRefresh>
