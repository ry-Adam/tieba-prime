<script lang="ts">
  import { untrack } from 'svelte';
  import ChevronLeft from 'lucide-svelte/icons/chevron-left';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import { openForumByName, openWebUrl } from '$lib/actions';
  import { api, errorText } from '$lib/api';
  import { webSpaceOf } from '$lib/desktop-bridge';
  import { data } from '$lib/stores/data.svelte';
  import { PagedList } from '$lib/stores/paged.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type {
    AuditEvent,
    ContentSnapshot,
    UserCard,
    UserDossier,
    UserLocalNote,
    UserSearchItem,
  } from '$lib/types';
  import { dedupeBy } from '$lib/utils/dedupe';
  import { countText, displayName, forumTitle } from '$lib/utils/format';
  import { portraitUrl } from '$lib/utils/links';
  import { scrollFade } from '$lib/utils/scroll-fade';
  import { openMenu } from '../ui/Menu.svelte';
  import PullToRefresh from '../ui/PullToRefresh.svelte';
  import State from '../ui/State.svelte';
  import DossierPane from './DossierPane.svelte';
  import HistoryAnalysisCard from './HistoryAnalysisCard.svelte';
  import ProfileDmPane from './ProfileDmPane.svelte';
  import ProfileHeader from './ProfileHeader.svelte';
  import ProfileModPane from './ProfileModPane.svelte';
  import ProfileNotePane from './ProfileNotePane.svelte';
  import ProfilePostsPane from './ProfilePostsPane.svelte';
  import ProfileRelationsPane from './ProfileRelationsPane.svelte';
  import UserBasicInfoModal from './UserBasicInfoModal.svelte';
  import { ProfileDmController } from './profile-chat.svelte';
  import {
    buildFollowedForums,
    buildProfileMenuItems,
    buildSeedCard,
    filterUserBanLogs,
    iconButton,
    isRawPortraitQuery,
    isSameAccount,
    plainPortrait,
    resolveProfileInitialTarget,
    shouldIgnoreProfileEscape,
    tabClass,
    type ProfileRelationKind,
    type ProfileTab,
  } from './profile-helpers';
  import { ProfilePostsController } from './profile-posts.svelte';

  let { query = '', id = '' }: { query?: string; id?: string } = $props();
  const targetId = $derived((query || id || '').trim());

  let card = $state<UserCard | null>(null);
  let loading = $state(false);
  let refreshing = $state(false);
  let error = $state<string | null>(null);
  let modLoading = $state(false);
  let modReady = $state(false);
  let modError = $state<string | null>(null);
  let seq = 0;

  let tab = $state<ProfileTab>('posts');
  let relationSubpage = $state<ProfileRelationKind | null>(null);
  let preselectForum = $state(false);
  let trail = $state<Array<{ query: string; tab: ProfileTab; relationSubpage: ProfileRelationKind | null }>>([]);
  let steppingInside = false;
  let pendingRelation: ProfileRelationKind | null = null;

  let scrolled = $state(false);
  let scrollEl = $state<HTMLElement>();
  let tabsAnchor = $state<HTMLElement>();
  let tabBar = $state<HTMLElement>();
  let analysisRound = $state(0);

  const dm = new ProfileDmController();
  const postsCtrl = new ProfilePostsController();
  const account = $derived(data.defaultAccount);
  const seed = $derived(data.getUserSeed(targetId));
  const shownCard = $derived<UserCard | null>(card ?? (seed ? buildSeedCard(seed) : null));
  const isSelf = $derived(isSameAccount(account, card, shownCard?.portrait || targetId, targetId));
  const showMod = $derived(!isSelf && data.showModTools && data.managed.length > 0);
  const showManageTab = $derived(!isSelf);
  $effect(() => {
    const q = targetId.trim();
    if (!q) {
      ui.activeProfile = null;
      return;
    }
    const c = shownCard;
    const portrait = c?.portrait || seed?.portrait || (q.startsWith('tb.') ? q : '');
    const userId = c?.user_id || undefined;
    const userName = c?.user_name || seed?.user_name || undefined;
    const nickName = c?.nick_name || seed?.nick_name || undefined;
    const display = shownName || nickName || userName || q;
    ui.activeProfile = {
      query: q,
      portrait,
      ...(userId && userId > 0 ? { user_id: userId } : {}),
      ...(userName ? { user_name: userName } : {}),
      ...(nickName ? { nick_name: nickName } : {}),
      display_name: display,
      ...(c?.tb_age ? { tb_age: c.tb_age } : {}),
      ...(shownIp ? { ip_location: shownIp } : {}),
      is_self: isSelf,
    };
  });

  $effect(() => {
    return () => {
      ui.activeProfile = null;
    };
  });

  const activeTab = $derived<ProfileTab>(tab === 'mod' && !showManageTab ? 'posts' : tab);

  const tabs = $derived<Array<{ value: ProfileTab; label: string; name: string }>>([
    { value: 'posts', label: '贴子', name: '贴子' },
    { value: 'forums', label: '关注的吧', name: '关注的吧' },
    { value: 'analysis', label: '分析', name: '分析' },
    ...(showManageTab ? [{ value: 'mod' as const, label: '管理', name: '管理' }] : []),
  ]);

  const shownName = $derived(
    shownCard ? displayName(shownCard) : isRawPortraitQuery(targetId) ? '' : targetId || '用户档案',
  );
  const fallbackAvatar = $derived(
    shownCard?.avatar_url || (isRawPortraitQuery(targetId) ? portraitUrl(targetId) : ''),
  );
  const shownIp = $derived(shownCard?.ip_location || seed?.ip_location || '');
  const shownLevel = $derived(seed?.level ?? 0);
  const note = $derived<UserLocalNote | null>(
    (shownCard?.portrait ? data.notes[shownCard.portrait] : undefined) ??
      shownCard?.local_note ??
      seed?.local_note ??
      null,
  );
  const bannedCount = $derived(shownCard?.managed_forum_statuses.filter((f) => f.is_blocked).length ?? 0);
  const isBawu = $derived(
    Boolean(seed?.is_bawu) || Boolean(shownCard?.managed_forum_statuses.some((f) => f.is_target_bawu)),
  );
  const pageKey = $derived(card?.portrait || seed?.portrait || (targetId.startsWith('tb.') ? targetId : ''));
  const relationKey = $derived(
    card ? (card.user_id > 0 ? String(card.user_id) : card.portrait || targetId) : pageKey,
  );

  let dossier = $state<UserDossier | null>(null);
  let dossierError = $state<string | null>(null);
  let dossierRequest: Promise<UserDossier | null> | null = null;
  let dossierSeq = 0;

  const hidesPosts = $derived(
    Boolean(card?.is_hide_posts) ||
      postsCtrl.hidden ||
      dossier?.privacy.post_visibility === 'hidden' ||
      dossier?.privacy.post_visibility === 'friends_only',
  );
  const recoveredCount = $derived(postsCtrl.items.filter((item) => item.source === 'search_fallback').length);

  let ownForumsLoading = $state(true);
  const followedForums = $derived(
    buildFollowedForums({
      isSelf,
      signForums: data.signForums?.forums,
      boundForums: data.forums.value,
      dossier,
      lookupAvatar: (fid) => data.forum(fid)?.avatar_url ?? '',
    }),
  );
  const forumsLoading = $derived(isSelf ? ownForumsLoading : !dossier && !dossierError);
  const ownForumsMissing = $derived(isSelf && !ownForumsLoading && !data.signForums);
  const hidesForums = $derived(!isSelf && !!dossier && dossier.privacy.like_visibility !== 'public');
  const hiddenForumTotal = $derived(dossier?.privacy.like_forum_count_hint || card?.like_forum_num || 0);

  const follows = new PagedList<UserSearchItem>(
    (page) => api.userFollows(relationKey, page, account?.id),
    (u) => u.portrait || String(u.user_id || u.user_name),
    () => (relationKey ? `follows:${relationKey}` : ''),
  );
  const fans = new PagedList<UserSearchItem>(
    (page) => api.userFans(relationKey, page, account?.id),
    (u) => u.portrait || String(u.user_id || u.user_name),
    () => (relationKey ? `fans:${relationKey}` : ''),
  );
  let followState = $state<Record<string, boolean>>({});
  let followBusy = $state<Record<string, boolean>>({});
  let followChanges = 0;

  let banLogs = $state<AuditEvent[]>([]);
  let banLogsError = $state<string | null>(null);
  let banLogsSeq = 0;
  const userLoops = $derived(
    pageKey ? dedupeBy(data.loops.value.filter((t) => plainPortrait(t.portrait) === plainPortrait(pageKey)), (t) => t.id) : [],
  );
  const blockedForums = $derived(dedupeBy(shownCard?.managed_forum_statuses.filter((f) => f.is_blocked) ?? [], (f) => f.fid));
  const userBanLogs = $derived(filterUserBanLogs(banLogs, card));

  async function loadUser(userId: string, force = false): Promise<void> {
    if (!userId) return;
    const mine = ++seq;
    const followMark = followChanges;
    error = null;
    if (!force) {
      card = swrCache.getUser(userId);
      modReady = false;
      modLoading = false;
    }
    loading = !card;
    refreshing = !!card;
    try {
      const fresh = await api.getUserCard(userId, { lite: true });
      if (mine !== seq) return;
      const next: UserCard = { ...fresh, managed_forum_statuses: card?.managed_forum_statuses ?? [] };
      if (card && followMark !== followChanges) {
        next.is_followed = card.is_followed;
        next.fan_num = card.fan_num;
      }
      card = next;
      followState[plainPortrait(next.portrait)] = next.is_followed;
      swrCache.setUser(userId, next);
      data.seedUser({
        portrait: next.portrait,
        nick_name: next.nick_name,
        user_name: next.user_name,
        avatar_url: next.avatar_url,
        ip_location: next.ip_location,
        local_note: next.local_note,
      });
    } catch (e) {
      if (mine === seq) error = errorText(e);
    } finally {
      if (mine === seq) {
        loading = false;
        refreshing = false;
      }
    }
  }

  async function loadModStatus(): Promise<void> {
    if (!showMod || !card || !pageKey) return;
    const mine = seq;
    modLoading = true;
    modError = null;
    try {
      const res = await api.getUserModStatus(pageKey);
      if (mine !== seq || !card) return;
      card.managed_forum_statuses = res.managed_forum_statuses;
      modReady = true;
      swrCache.setUser(targetId, $state.snapshot(card));
    } catch (e) {
      if (mine === seq) modError = errorText(e);
    } finally {
      if (mine === seq) modLoading = false;
    }
  }

  async function refreshAfterModerate(): Promise<void> {
    swrCache.invalidateUser(pageKey);
    swrCache.forget(`dossier:${pageKey}`);
    await Promise.all([loadUser(targetId, true), loadModStatus()]);
  }

  async function refreshAll(): Promise<void> {
    if (!targetId || refreshing || loading) return;
    swrCache.invalidateUser(pageKey || targetId);
    swrCache.forget(`dossier:${pageKey}`);
    dossierSeq += 1;
    dossier = null;
    dossierRequest = null;
    dossierError = null;
    analysisRound += 1;
    await loadUser(targetId, true);
    if (showMod) void loadModStatus();
    if (activeTab === 'posts') void postsCtrl.load(pageKey, card?.local_snapshots ?? []);
    else postsCtrl.invalidate();
    for (const [key, list] of [['follows', follows], ['fans', fans]] as const) {
      if (relationSubpage === key) void list.reload();
      else list.reset();
    }
    if (activeTab === 'forums') loadForums(true);
    if (activeTab === 'mod' && showMod) void loadBanLogs();
  }

  function loadDossier(): Promise<UserDossier | null> {
    if (!pageKey) return Promise.resolve(null);
    if (dossier) return Promise.resolve(dossier);
    if (dossierRequest) return dossierRequest;
    const mine = ++dossierSeq;
    const key = pageKey;
    const memo = `dossier:${key}`;
    dossierError = null;
    if (swrCache.isFreshMemo(memo)) {
      const cached = swrCache.peek<UserDossier>(memo);
      if (cached) {
        dossier = cached;
        return Promise.resolve(cached);
      }
    }
    dossierRequest = api.getUserDossier(key).then(
      (res) => {
        if (mine !== dossierSeq) return null;
        dossier = res;
        swrCache.stash(memo, res);
        return res;
      },
      (e) => {
        if (mine === dossierSeq) {
          dossierError = errorText(e);
          dossierRequest = null;
        }
        return null;
      },
    );
    return dossierRequest;
  }

  function loadForums(force = false): void {
    if (isSelf) {
      data.forums.ensure();
      ownForumsLoading = true;
      void data.loadSignForums(force).finally(() => (ownForumsLoading = false));
    } else void loadDossier();
  }

  function leaveFor(go: () => void): void {
    if (!ui.dockDrawer) ui.closeDrawer();
    go();
  }

  function openSnapshot(item: ContentSnapshot): void {
    swrCache.seedThreadPreview({
      tid: item.tid,
      fid: item.fid || undefined,
      fname: item.fname || undefined,
      title: item.title || undefined,
      author_avatar: fallbackAvatar || undefined,
      author_name: shownName || undefined,
      author_portrait: shownCard?.portrait || targetId || undefined,
    });
    leaveFor(() =>
      workspace.openThread({
        tid: item.tid,
        fid: item.fid || undefined,
        pid: item.pid,
        cid: item.cid,
        floor: item.floor,
        title: item.title,
      }),
    );
  }

  function openForum(f: { fid?: number | null; fname: string; avatar?: string; level?: number }): void {
    leaveFor(() => {
      if (!f.fid) return openForumByName(f.fname);
      swrCache.seedForumPreview({ fid: f.fid, fname: f.fname });
      data.seedForum({ fid: f.fid, fname: f.fname, avatar_url: f.avatar });
      data.recordForumVisit({ fid: f.fid, fname: f.fname, avatar: f.avatar, level: f.level });
      workspace.openForum(f.fid, forumTitle(f.fname));
    });
  }

  async function toggleFollow(portraitOrUid: string, follow: boolean): Promise<void> {
    if (!account) return ui.openLogin();
    const key = plainPortrait(portraitOrUid);
    if (!key || followBusy[key]) return;
    const apply = (value: boolean) => {
      followState[key] = value;
      if (card && plainPortrait(card.portrait) === key && card.is_followed !== value) {
        card.is_followed = value;
        card.fan_num = Math.max(0, card.fan_num + (value ? 1 : -1));
      }
    };
    followChanges += 1;
    followBusy[key] = true;
    apply(follow);
    try {
      const res = await api.setUserFollow(key, { follow });
      apply(res.followed);
      swrCache.invalidateUser(key);
      if (card && plainPortrait(card.portrait) === key) swrCache.setUser(targetId, $state.snapshot(card));
      ui.toast(res.followed ? '已关注' : '已取消关注', 'success');
    } catch (e) {
      apply(!follow);
      ui.toast(errorText(e), 'danger');
    } finally {
      followChanges += 1;
      followBusy[key] = false;
    }
  }

  function openUser(u: UserSearchItem): void {
    const next = u.portrait || u.user_name;
    if (!next || next === targetId) return;
    data.seedUser({
      portrait: u.portrait || u.user_name,
      nick_name: u.nick_name,
      user_name: u.user_name,
      avatar_url: u.avatar_url,
      ip_location: u.ip_location,
    });
    trail = [...trail, { query: targetId, tab: activeTab, relationSubpage }];
    steppingInside = true;
    pendingRelation = null;
    ui.openProfile(next, { initialTab: 'posts' });
  }

  function stepBack(): void {
    if (dm.open) {
      dm.open = false;
      return;
    }
    if (relationSubpage !== null) {
      relationSubpage = null;
      return;
    }
    const last = trail.at(-1);
    if (!last) return ui.closeDrawer();
    trail = trail.slice(0, -1);
    pendingRelation = last.relationSubpage;
    steppingInside = true;
    ui.openProfile(last.query, { initialTab: last.tab });
  }

  function openRelationSubpage(kind: ProfileRelationKind): void {
    relationSubpage = kind;
  }

  async function loadBanLogs(): Promise<void> {
    if (!showMod) return;
    const mySeq = ++banLogsSeq;
    const capturedTarget = targetId;
    data.loops.ensure();
    banLogsError = null;
    try {
      const next = await api.auditLogs(200);
      if (mySeq !== banLogsSeq || targetId !== capturedTarget) return;
      banLogs = next;
    } catch (e) {
      if (mySeq === banLogsSeq && targetId === capturedTarget) banLogsError = errorText(e);
    }
  }

  function noteSaved(saved: UserLocalNote): void {
    if (card) card.local_note = saved;
    if (!saved.portrait) return;
    data.notes[saved.portrait] = saved;
    data.seedUser({ portrait: saved.portrait, local_note: saved });
    swrCache.invalidateUser(saved.portrait);
  }

  function selectTab(next: ProfileTab): void {
    tab = next;
    if (scrollEl && tabsAnchor) scrollEl.scrollTop = Math.min(scrollEl.scrollTop, tabsAnchor.offsetTop - 48);
  }

  function openMore(event: MouseEvent): void {
    if (!shownCard) return;
    openMenu(event, buildProfileMenuItems(shownCard, shownName, leaveFor));
  }

  $effect(() => {
    const next = targetId;
    untrack(() => {
      if (!steppingInside) {
        trail = [];
        pendingRelation = null;
      }
      steppingInside = false;
      const resolved = resolveProfileInitialTarget(ui.profileInitialTab);
      tab = resolved.tab;
      relationSubpage = pendingRelation ?? resolved.relationSubpage;
      pendingRelation = null;
      ui.profileInitialTab = null;
      preselectForum = ui.profileFocusBan;
      ui.profileFocusBan = false;
      scrolled = false;
      dm.reset();
      postsCtrl.reset();
      dossierSeq += 1;
      dossier = null;
      dossierRequest = null;
      dossierError = null;
      ownForumsLoading = true;
      modReady = false;
      modLoading = false;
      modError = null;
      banLogsSeq += 1;
      banLogs = [];
      banLogsError = null;
      follows.reset();
      fans.reset();
      if (scrollEl) scrollEl.scrollTop = 0;
      if (next) void loadUser(next);
      else {
        seq += 1;
        card = null;
        loading = false;
        refreshing = false;
        error = null;
      }
    });
  });

  $effect(() => {
    const want = ui.profileInitialTab;
    if (!want) return;
    untrack(() => {
      const resolved = resolveProfileInitialTarget(want);
      if (resolved.relationSubpage) {
        relationSubpage = resolved.relationSubpage;
      } else {
        relationSubpage = null;
        selectTab(resolved.tab);
      }
      ui.profileInitialTab = null;
    });
  });

  $effect(() => {
    if (!showMod || !card || !pageKey) return;
    untrack(() => {
      if (!modReady && !modLoading && !modError) void loadModStatus();
    });
  });

  $effect(() => {
    const current = activeTab;
    const rel = relationSubpage;
    const page = pageKey;
    const relation = relationKey;
    void [targetId, isSelf];
    untrack(() => {
      if (current === 'posts' && page && !postsCtrl.loaded && !postsCtrl.loading) {
        void postsCtrl.load(page, card?.local_snapshots ?? []);
      }
      if (current === 'forums' && page) loadForums();
      if (rel === 'follows' && relation && !follows.loaded && !follows.loading) {
        follows.restore();
        void follows.reload();
      }
      if (rel === 'fans' && relation && !fans.loaded && !fans.loading) {
        fans.restore();
        void fans.reload();
      }
      if (current === 'mod' && showMod) void loadBanLogs();
    });
  });

  $effect(() => {
    void [activeTab, tabs.length];
    const on = tabBar?.querySelector<HTMLElement>('[aria-checked="true"]');
    if (tabBar && on) tabBar.scrollTo({ left: on.offsetLeft - tabBar.clientWidth / 2 + on.offsetWidth / 2 });
  });

  $effect(() => {
    if (!ui.mobile || ui.assistantOpen || (!dm.open && relationSubpage === null && !trail.length)) return;
    return untrack(() => ui.pushLayer('profile-inner', stepBack));
  });

  function onEscape(event: KeyboardEvent): void {
    if (shouldIgnoreProfileEscape(ui, event)) return;
    if (ui.profileBasicInfoOpen) {
      event.preventDefault();
      ui.profileBasicInfoOpen = false;
      return;
    }
    const ours = ui.topLayerId === 'profile-inner' || (!ui.hasLayer && (dm.open || relationSubpage !== null));
    if (!ours) return;
    event.preventDefault();
    stepBack();
  }
</script>

<svelte:window onkeydowncapture={onEscape} />

<div class="relative flex h-full min-h-0 flex-col bg-panel">
  <h2 class="sr-only">个人档案</h2>
  <PullToRefresh
    bind:scroller={scrollEl}
    class="scroll-y relative min-h-0 flex-1"
    inert={dm.open || relationSubpage !== null}
    onscroll={(e) => (scrolled = (e.currentTarget as HTMLElement).scrollTop > 72)}
    onRefresh={refreshAll}
  >
    <ProfileHeader
      {card}
      {shownCard}
      {seed}
      {shownName}
      {fallbackAvatar}
      {shownIp}
      {shownLevel}
      {isSelf}
      {showMod}
      {isBawu}
      {bannedCount}
      {note}
      {loading}
      {error}
      {scrolled}
      hasTrail={trail.length > 0}
      {followState}
      {followBusy}
      onStepBack={stepBack}
      onClose={() => ui.closeDrawer()}
      onOpenMore={openMore}
      onToggleFollow={(k, f) => void toggleFollow(k, f)}
      onOpenChat={() => dm.openChat(card, account)}
      onSelectTab={selectTab}
      onOpenRelations={openRelationSubpage}
      onRefreshAll={() => void refreshAll()}
      onRetryLoad={() => void loadUser(targetId)}
    />

    {#if shownCard}
      <div bind:this={tabsAnchor}></div>
      <div class="sticky {ui.shortViewport ? 'top-10' : 'top-12'} z-10 border-b border-line bg-panel">
        <div bind:this={tabBar} class="no-bar flex items-stretch overflow-x-auto px-2 sm:gap-1" role="radiogroup" aria-label="用户档案页签" {@attach scrollFade}>
          {#each tabs as t (t.value)}
            <button type="button" role="radio" aria-checked={activeTab === t.value} aria-label={t.name} class={tabClass(activeTab === t.value, ui.shortViewport)} onclick={() => selectTab(t.value)}>{t.label}</button>
          {/each}
        </div>
      </div>

      <div class="min-h-80 pb-[calc(24px+env(safe-area-inset-bottom))]" data-testid="profile-tab-{activeTab}">
        {#if activeTab === 'posts'}
          <ProfilePostsPane
            posts={postsCtrl.items}
            bind:postFilter={postsCtrl.filter}
            postsLoaded={postsCtrl.loaded}
            postsLoading={postsCtrl.loading}
            postsMore={postsCtrl.hasMore}
            postsError={postsCtrl.error}
            {hidesPosts}
            {isSelf}
            {recoveredCount}
            onLoadPosts={(more) => void postsCtrl.load(pageKey, card?.local_snapshots ?? [], more)}
            onOpenForum={openForum}
            onOpenSnapshot={openSnapshot}
          />
        {:else if activeTab === 'forums'}
          <ProfileRelationsPane
            mode="forums"
            {isSelf}
            accountPortrait={account?.portrait ?? ''}
            accountUserId={account?.user_id ?? 0}
            {hidesForums}
            {hiddenForumTotal}
            {ownForumsMissing}
            {followedForums}
            {forumsLoading}
            {dossierError}
            {followState}
            {followBusy}
            onLoadForums={loadForums}
            onOpenForum={openForum}
            onOpenUser={openUser}
            onToggleFollow={(k, f) => void toggleFollow(k, f)}
            onGoAnalysis={() => selectTab('analysis')}
          />
        {:else if activeTab === 'analysis'}
          {#if pageKey}
            {#key `${pageKey}:${analysisRound}`}
              <div class="space-y-4 p-4">
                <HistoryAnalysisCard portrait={pageKey} />
                <DossierPane portrait={pageKey} card={shownCard} onopenSnapshot={openSnapshot} />
              </div>
            {/key}
          {:else}
            <State loading compact />
          {/if}
        {:else if activeTab === 'mod'}
          <div class="space-y-4 p-4">
            {#if showMod}
              <ProfileModPane
                {card}
                {modReady}
                {modLoading}
                {modError}
                {error}
                {preselectForum}
                onRetryMod={() => void loadModStatus()}
                onRetryUser={() => void loadUser(targetId)}
                onRefreshAfterModerate={refreshAfterModerate}
              />
              <div class="flex items-center gap-2 pt-1">
                <span class="h-px flex-1 bg-line" aria-hidden="true"></span>
                <span class="text-xs font-medium text-ink-3">本地备注与记录</span>
                <span class="h-px flex-1 bg-line" aria-hidden="true"></span>
              </div>
            {/if}
            <ProfileNotePane
              {shownCard}
              {note}
              {showMod}
              {blockedForums}
              {userLoops}
              {userBanLogs}
              {banLogsError}
              onNoteSaved={noteSaved}
              onRetryBanLogs={() => void loadBanLogs()}
            />
          </div>
        {/if}
      </div>
    {/if}
  </PullToRefresh>

  {#if ui.profileBasicInfoOpen && shownCard}
    <UserBasicInfoModal
      open={ui.profileBasicInfoOpen}
      card={shownCard}
      ipLocation={shownIp}
      aliases={dossier?.aliases ?? []}
      onclose={() => (ui.profileBasicInfoOpen = false)}
    />
  {/if}

  {#if relationSubpage}
    {const relKind = $derived(relationSubpage)}
    {const relList = $derived(relKind === 'follows' ? follows : fans)}
    {const relCount = $derived(card ? (relKind === 'follows' ? card.follow_num : card.fan_num) : 0)}
    {const relTitle = $derived(`${isSelf ? '我的' : 'TA的'}${relKind === 'follows' ? '关注' : '粉丝'}`)}
    <section
      class="absolute inset-0 z-30 flex flex-col bg-panel"
      aria-label={relTitle}
      data-testid="profile-relations-subpage"
    >
      <header
        class="flex shrink-0 items-center border-b border-line bg-panel px-2 pt-[env(safe-area-inset-top,0px)] pr-[max(0.5rem,env(safe-area-inset-right,0px))] pl-[max(0.5rem,env(safe-area-inset-left,0px))] {ui.shortViewport ? 'min-h-10' : 'min-h-12'}"
      >
        <button
          type="button"
          class={iconButton}
          aria-label="返回"
          data-testid="profile-relations-back"
          onclick={stepBack}
        >
          <ChevronLeft size={20} />
        </button>
        <h3 class="min-w-0 flex-1 truncate text-center text-sm font-semibold text-ink">
          {relTitle}{#if card && relCount > 0}<span class="ml-1 font-normal text-ink-3 tabular-nums">({countText(relCount)})</span>{/if}
        </h3>
        <button
          type="button"
          class="icon-btn shrink-0 {ui.assistantOpen ? 'bg-accent-soft text-accent-text' : ''}"
          aria-label="打开 AI 助手"
          title="打开 AI 助手"
          data-testid="profile-relation-assistant-btn"
          onclick={() => (ui.assistantOpen = !ui.assistantOpen)}
        >
          <Sparkles size={19} />
        </button>
      </header>
      <PullToRefresh
        class="scroll-y min-h-0 flex-1 pb-[calc(24px+env(safe-area-inset-bottom))]"
        onRefresh={() => relList.reload()}
      >
        {#if !relationKey && loading}
          <div class="divide-y divide-line" aria-busy="true" aria-label="正在加载" data-testid="profile-people-skeleton">
            {#each [0, 1, 2, 3, 4] as i (i)}
              <div class="flex items-center gap-3 px-4 py-3">
                <span class="block size-10 shrink-0 animate-pulse rounded-full bg-sunken"></span>
                <div class="min-w-0 flex-1 space-y-1.5">
                  <span class="block h-4 animate-pulse rounded-sm bg-sunken {i % 2 === 0 ? 'w-24' : 'w-28'}"></span>
                  <span class="block h-3 w-36 animate-pulse rounded-sm bg-sunken/70"></span>
                </div>
                <span class="block h-8 w-16 shrink-0 animate-pulse rounded-lg bg-sunken/80"></span>
              </div>
            {/each}
          </div>
        {:else if !relationKey && error}
          <State compact title="加载失败" text={error} retry={() => void loadUser(targetId)} />
        {:else}
          <ProfileRelationsPane
            mode={relKind}
            {isSelf}
            accountPortrait={account?.portrait ?? ''}
            accountUserId={account?.user_id ?? 0}
            {hidesForums}
            {hiddenForumTotal}
            {ownForumsMissing}
            {followedForums}
            {forumsLoading}
            {dossierError}
            peopleList={relList}
            peopleEmptyText={relKind === 'follows' ? '暂无公开的关注' : '暂无公开的粉丝'}
            {followState}
            {followBusy}
            onLoadForums={loadForums}
            onOpenForum={openForum}
            onOpenUser={openUser}
            onToggleFollow={(k, f) => void toggleFollow(k, f)}
            onGoAnalysis={() => {
              relationSubpage = null;
              selectTab('analysis');
            }}
          />
        {/if}
      </PullToRefresh>
    </section>
  {/if}

  {#if dm.open && card}
    <ProfileDmPane
      {shownName}
      avatarUrl={card.avatar_url}
      bind:chatScroll={dm.scrollEl}
      bind:chatInput={dm.inputEl}
      bind:draft={dm.draft}
      messages={dm.messages}
      pendingMsgIds={dm.pendingMsgIds}
      chatLoading={dm.loading}
      chatError={dm.error}
      chatNotice={dm.notice}
      chatMore={dm.hasMore}
      sending={dm.sending}
      sendProblem={dm.sendProblem}
      onClose={() => (dm.open = false)}
      onLoadChat={(older) => void dm.load(card, account, older)}
      onSendChat={() => void dm.send(() => card, () => account)}
      onOpenWebUrl={(url) => leaveFor(() => openWebUrl(url, webSpaceOf(account), '贴吧私信'))}
    />
  {/if}
</div>
