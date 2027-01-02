<script lang="ts">
  import { tick, untrack } from 'svelte';
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import Plus from 'lucide-svelte/icons/plus';
  import { openWebUrl, webUrl } from '$lib/actions';
  import { api } from '$lib/api';
  import { getBeijingDateKey } from '$lib/utils/beijing-date';
  import Feed from '$lib/components/browse/Feed.svelte';
  import NewThreadModal from '$lib/components/browse/NewThreadModal.svelte';
  import {
    buildForumMetaParts,
    filterCustomNavTabs,
    isManagedForum,
    MOD_SECTIONS,
    normalizeForumSort,
  } from '$lib/components/forum/forum-helpers';
  import ForumHeroHeader from '$lib/components/forum/ForumHeroHeader.svelte';
  import ForumInfoRail from '$lib/components/forum/ForumInfoRail.svelte';
  import ForumModGate from '$lib/components/forum/ForumModGate.svelte';
  import ForumSectionBar from '$lib/components/forum/ForumSectionBar.svelte';
  import LazyView from '$lib/components/shell/LazyView.svelte';
  import { openMenu } from '$lib/components/ui/Menu.svelte';
  import Segmented from '$lib/components/ui/Segmented.svelte';
  import PullToRefresh from '$lib/components/ui/PullToRefresh.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace, type ForumSection, type ForumTab } from '$lib/stores/workspace.svelte';
  import type { Forum, ForumFeedMeta, ForumGoodClassify, ForumNavTab, ForumUserLevel } from '$lib/types';
  import { formatActionError } from '$lib/utils/error';
  import { countText, forumTitle } from '$lib/utils/format';
  import { loadPref, savePref } from '$lib/utils/storage';

  let { tab }: { tab: ForumTab } = $props();

  let localSigned = $state(false);
  let localSignedDateCst = $state<string | null>(null);
  let signLoading = $state(false);
  let localFollowed = $state<boolean | null>(null);
  let followLoading = $state(false);
  let newThreadOpen = $state(false);
  let analysisModalOpen = $state(false);
  let modVerifyKey = $state('');
  let modVerifyStatus = $state<'idle' | 'loading' | 'done' | 'error'>('idle');
  let modVerifyError = $state<string | null>(null);

  const rawSort = loadPref('feed.sort', 0);
  const initialSort = normalizeForumSort(rawSort);
  if (rawSort !== initialSort) savePref('feed.sort', initialSort);
  let sort = $state(initialSort);
  let latestSort = $state(initialSort === 1 ? 1 : 0);
  let goodOnly = $state(false);
  let goodClassId = $state(0);
  let goodClassifies = $state<ForumGoodClassify[]>([]);
  let navTabs = $state<ForumNavTab[]>([]);
  let userLevel = $state<ForumUserLevel | null>(null);
  let feedMeta = $state<ForumFeedMeta | null>(null);
  let activeNavTab = $state<ForumNavTab | null>(null);
  let scroller = $state<HTMLElement>();
  let refreshTick = $state(0);

  const forum = $derived(data.forum(tab.fid));
  const forumPreview = $derived(swrCache.getForumPreview(tab.fid));
  const forumSeed = $derived(data.getForumSeed(tab.fid));
  const signEntry = $derived(data.signForums?.forums.find((f) => Number(f.fid) === tab.fid) ?? null);
  const effectiveFname = $derived(
    (forum?.fname || tab.fname || forumPreview?.fname || forumSeed?.fname || tab.title.replace(/吧$/, '') || '').trim(),
  );
  const displayFname = $derived(effectiveFname || tab.title || '');
  const effectiveForumPreview = $derived.by(() => {
    const base = forumPreview;
    if (!feedMeta) return base ?? undefined;
    return {
      ...base,
      fid: tab.fid,
      fname: base?.fname || effectiveFname || tab.title,
      avatar_url: base?.avatar_url || feedMeta.avatar_url || '',
      slogan: base?.slogan || feedMeta.slogan || '',
      member_num: base?.member_num || feedMeta.member_num || 0,
      post_num: base?.post_num || feedMeta.post_num || 0,
    };
  });
  const displayAvatar = $derived(
    forum?.avatar_url ||
      effectiveForumPreview?.avatar_url ||
      forumSeed?.avatar_url ||
      signEntry?.avatar ||
      '',
  );
  $effect(() => {
    const avatar = displayAvatar;
    if (!avatar) return;
    const img = new Image();
    img.src = avatar;
  });
  const displayLevel = $derived(userLevel?.level_id || forumSeed?.user_level || signEntry?.user_level || 0);
  const forumMetaParts = $derived(buildForumMetaParts(forum, effectiveForumPreview, countText));
  const signedToday = $derived(
    Boolean(signEntry?.is_sign_in || (localSigned && localSignedDateCst === getBeijingDateKey())),
  );
  const isFollowed = $derived(localFollowed ?? Boolean(forum || signEntry));
  const managed = $derived(isManagedForum(forum));
  const requestedModSection = $derived(MOD_SECTIONS.has(tab.section));
  const effectiveFid = $derived(forum?.fid ?? tab.fid);
  const forumNeedsVerify = $derived(!forum || forum.bawu_role === 'none');
  const currentVerifyKey = $derived(`${data.defaultAccount?.id ?? swrCache.scope}:${effectiveFid}`);
  const section = $derived(tab.section || 'feed');
  const pendingAppeals = $derived(
    data.moderationReminders?.forums.find((item) => item.fid === effectiveFid)?.pending_appeals ?? 0,
  );
  const unreadAppeals = $derived(data.unreadAppealsForForum(effectiveFid));

  $effect(() => {
    if (tab.section === 'appeals' && pendingAppeals > 0) {
      const fid = effectiveFid;
      untrack(() => data.markForumAppealsSeen(fid));
    }
  });
  const showModGate = $derived(requestedModSection && !managed);
  const showColdSkeleton = $derived(
    !forum && !forumPreview && !forumSeed && !signEntry && !effectiveFname && (data.forums.loading || !data.forums.loaded),
  );
  const isHotTab = $derived(!goodOnly && !activeNavTab && sort === 2);
  const isLatestTab = $derived(!goodOnly && !activeNavTab && sort !== 2);
  const customNavTabs = $derived(filterCustomNavTabs(navTabs.length ? navTabs : forum?.nav_tabs));

  async function toggleFollow() {
    if (followLoading) return;
    const reqFid = tab.fid;
    const accountId = forum?.managed_by_account_id ?? data.defaultAccount?.id ?? null;
    if (!accountId) {
      ui.toast('请先登录贴吧账号后再关注', 'info');
      ui.openLogin();
      return;
    }
    const prev = isFollowed;
    const next = !prev;
    if (!next) {
      const { ok } = await ui.ask({
        title: '取消关注贴吧',
        body: `确认取消关注「${forumTitle(displayFname)}」？`,
        okLabel: '取消关注',
        danger: true,
      });
      if (!ok || tab.fid !== reqFid) return;
    }
    localFollowed = next;
    followLoading = true;
    try {
      const res = await api.setForumFollow(reqFid, {
        account_id: accountId,
        fname: displayFname.replace(/吧$/, ''),
        follow: next,
      });
      if (tab.fid !== reqFid) return;
      localFollowed = res.followed;
      ui.toast(res.message || (res.followed ? '已关注该贴吧' : '取消关注'), 'success');
      void data.forums.load();
      void data.loadSignForums(true);
    } catch (e) {
      if (tab.fid !== reqFid) return;
      localFollowed = prev;
      ui.toast(formatActionError(next ? '关注失败' : '取消关注失败', e), 'danger');
    } finally {
      followLoading = false;
    }
  }

  async function signInForum() {
    if (signLoading || signedToday) return;
    const reqFid = tab.fid;
    const targetFname = displayFname.replace(/吧$/, '');
    const accountId = forum?.managed_by_account_id ?? data.defaultAccount?.id ?? null;
    if (!accountId) {
      ui.toast('请先登录贴吧账号后再签到', 'info');
      ui.openLogin();
      return;
    }
    const prevSigned = localSigned;
    const prevSignedDate = localSignedDateCst;
    localSigned = true;
    localSignedDateCst = getBeijingDateKey();
    signLoading = true;
    try {
      const res = await api.sign.forum({ account_id: accountId, fid: reqFid, fname: targetFname });
      if (tab.fid !== reqFid) return;
      if (res.status === 'success' || res.status === 'already_signed') {
        ui.toast(
          res.status === 'already_signed' ? '今日已签到' : res.message || `签到成功${res.exp_gain > 0 ? ` +${res.exp_gain}` : ''}`,
          'success',
        );
        void data.loadSignForums(true);
      } else {
        localSigned = prevSigned;
        localSignedDateCst = prevSignedDate;
        ui.toast(res.message || '签到未完成', 'info');
      }
    } catch (e) {
      if (tab.fid !== reqFid) return;
      localSigned = prevSigned;
      localSignedDateCst = prevSignedDate;
      ui.toast(formatActionError('签到失败', e), 'danger');
    } finally {
      signLoading = false;
    }
  }

  function openNewThread() {
    if (!(forum?.managed_by_account_id ?? data.defaultAccount?.id ?? null)) {
      ui.toast('请先登录贴吧账号后再发帖', 'info');
      ui.openLogin();
      return;
    }
    newThreadOpen = true;
  }

  function handleThreadCreated(created: { tid: number; fid: number; fname: string; title: string; message: string }) {
    newThreadOpen = false;
    tab.section = 'feed';
    refreshTick += 1;
    if (created.tid > 0) {
      swrCache.seedThreadPreview({
        tid: created.tid,
        fid: created.fid || tab.fid,
        fname: created.fname || displayFname,
        title: created.title,
      });
      workspace.openThread({ tid: created.tid, fid: created.fid || tab.fid, title: created.title });
    }
  }

  $effect(() => {
    void tab.fid;
    localSigned = false;
    localFollowed = null;
    newThreadOpen = false;
    analysisModalOpen = false;
    goodClassId = 0;
    goodClassifies = [];
    navTabs = [];
    userLevel = null;
    feedMeta = null;
    activeNavTab = null;
    userLevel = null;
  });

  $effect(() => {
    void [tab.fid, tab.goodJump];
    untrack(() => {
      if (tab.goodOnly) {
        activeNavTab = null;
        goodClassId = 0;
        goodOnly = true;
      }
    });
  });

  function runVerifyMod(fid: number, force = false) {
    const key = `${data.defaultAccount?.id ?? swrCache.scope}:${fid}`;
    if (!force && modVerifyKey === key && (modVerifyStatus === 'loading' || modVerifyStatus === 'done' || modVerifyStatus === 'error')) {
      return;
    }
    modVerifyKey = key;
    modVerifyStatus = 'loading';
    modVerifyError = null;
    void api
      .verifyForumMod(fid)
      .then(() => {
        if (modVerifyKey !== key) return;
        modVerifyStatus = 'done';
        void data.forums.load();
      })
      .catch((error) => {
        if (modVerifyKey !== key) return;
        modVerifyStatus = 'error';
        modVerifyError = formatActionError('核验吧务权限失败', error);
      });
  }

  $effect(() => {
    const needMod = requestedModSection;
    const isManaged = managed;
    const loaded = data.forums.loaded;
    const loading = data.forums.loading;
    const needsVerify = forumNeedsVerify;
    const fid = effectiveFid;
    const vKey = currentVerifyKey;
    if (!needMod || isManaged) return;
    untrack(() => {
      if (!loaded && !loading) {
        void data.forums.load();
        void data.refreshModerationReminders(false);
      }
      if (needsVerify && (modVerifyKey !== vKey || modVerifyStatus === 'idle')) {
        runVerifyMod(fid);
      }
    });
  });

  function selectGoodTab() {
    activeNavTab = null;
    goodOnly = true;
    goodClassId = 0;
  }

  function selectHotTab() {
    activeNavTab = null;
    goodOnly = false;
    goodClassId = 0;
    sort = 2;
    savePref('feed.sort', 2);
  }

  function selectLatestTab() {
    activeNavTab = null;
    goodOnly = false;
    goodClassId = 0;
    sort = latestSort;
    savePref('feed.sort', latestSort);
  }

  function openForumSearch() {
    const targetName = displayFname.replace(/吧$/, '').trim();
    data.setSearchForumScope({ fid: tab.fid, fname: targetName });
    if (workspace.activeId !== 'page:search') workspace.openPage('search');
  }

  const sections = $derived<{ value: ForumSection; label: string; count?: number }[]>([
    { value: 'blocks', label: '封禁中' },
    { value: 'appeals', label: '申诉', count: pendingAppeals },
  ]);
  const additionalSections: { value: ForumSection; label: string }[] = [
    { value: 'keywords', label: '关键词' },
    { value: 'logs', label: '操作记录' },
    { value: 'patrol', label: '自动巡检' },
    { value: 'more', label: '更多管理' },
  ];
  const additionalSection = $derived(additionalSections.find((item) => item.value === section));

  function openModerationMenu(event: MouseEvent) {
    openMenu(event, additionalSections.map(({ label, value }) => ({
      label,
      run: () => (tab.section = value),
    })));
  }

  const loadForumKeywords = () => import('$lib/components/forum/ForumKeywords.svelte');
  const loadForumBlocks = () => import('$lib/components/browse/ForumBlocks.svelte');
  const loadForumAppeals = () => import('$lib/components/browse/ForumAppeals.svelte');
  const loadForumLogs = () => import('$lib/components/browse/ForumLogs.svelte');
  const loadForumPatrol = () => import('$lib/components/browse/ForumPatrol.svelte');
  const loadForumMoreAdmin = () => import('$lib/components/forum/ForumMoreAdmin.svelte');
  const loadAnalysisProfileModal = () => import('$lib/components/forum/ForumAnalysisProfileModal.svelte');

  let lastRecordedFid: number | null = null;
  $effect(() => {
    if (!forum) return;
    const fid = forum.fid;
    const fname = forum.fname;
    const avatar = forum.avatar_url;
    const level = forumSeed?.user_level ?? 0;
    untrack(() => {
      if (lastRecordedFid !== fid) {
        lastRecordedFid = fid;
        data.recordForumVisit({ fid, fname, avatar, level });
      }
    });
  });

  async function refreshSection() {
    refreshTick += 1;
    await new Promise((resolve) => setTimeout(resolve, 250));
  }

  $effect(() => {
    void section;
    scroller?.scrollTo({ top: 0 });
  });

  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- imperative scroll offset cache, never read in template/$derived
  const savedScroll = new Map<string, number>();
  let currentTabKey = '';
  let lastSavedY = 0;

  function backToFeed() {
    workspace.returnToForumFeed(tab);
  }

  $effect(() => {
    const key = tab.id;
    const target = scroller;
    if (!target || key === currentTabKey) return;
    if (currentTabKey) savedScroll.set(currentTabKey, lastSavedY);
    currentTabKey = key;
    const y = savedScroll.get(key) ?? 0;
    lastSavedY = y;
    void tick().then(() => {
      target.scrollTop = y;
    });
  });

  async function remove(item: Forum) {
    const res = await ui.ask({
      title: `移除${forumTitle(item.fname)}？`,
      body: '只会从列表移除，贴吧里的内容和吧务权限不受影响。需要时可以再加回来。',
      okLabel: '移除',
      danger: true,
    });
    if (!res.ok) return;
    await api.removeForum(item.fid);
    void data.forums.load();
    workspace.close(tab.id);
  }

  const openOriginal = (item: Forum) =>
    openWebUrl(webUrl.forum(item.fname), item.managed_by_account_id ?? undefined, forumTitle(item.fname));
</script>

<PullToRefresh
  bind:scroller
  class="scroll-y h-full bg-bg max-md:bg-panel"
  onRefresh={refreshSection}
  onscroll={() => {
    if (scroller) lastSavedY = scroller.scrollTop;
  }}
>
  <div class="mx-auto w-full max-w-[1180px] px-4 pt-3 pb-16 max-md:px-0 max-md:pt-0 max-md:pb-24 [@media(max-height:480px)]:pt-1">
    {#if requestedModSection}
      <section class="mx-auto max-w-4xl max-md:px-3.5" aria-labelledby={`forum-mod-title-${tab.id}`}>
        <header class="sticky top-0 z-20 border-b border-line bg-bg/95 py-3 backdrop-blur-md max-md:bg-panel/95 max-md:pt-[max(0.75rem,env(safe-area-inset-top,0px))]">
          <div class="flex items-center justify-between gap-2">
            <button type="button" class="btn btn-quiet min-h-9 min-w-0 max-w-full gap-1.5 px-2 text-sm" onclick={backToFeed}>
              <ArrowLeft size={16} class="shrink-0" />
              <span class="truncate">返回 {forumTitle(displayFname)}</span>
            </button>
            {#if ui.mobile}
              <button
                type="button"
                class="icon-btn shrink-0 {ui.assistantOpen ? 'bg-accent-soft text-accent-text' : ''}"
                aria-label="打开 AI 助手"
                title="打开 AI 助手"
                data-testid="forum-mod-assistant-btn"
                onclick={() => (ui.assistantOpen = !ui.assistantOpen)}
              >
                <Sparkles size={19} />
              </button>
            {/if}
          </div>
          <h1 id={`forum-mod-title-${tab.id}`} class="mt-2 mb-3 px-2 text-lg font-semibold text-ink">本吧吧务管理</h1>
          {#if managed}
            <div class="flex flex-wrap items-center gap-2">
              <Segmented value={section} label="吧务管理分区" options={sections} onchange={(value) => (tab.section = value)} />
              <button type="button" class="btn btn-quiet min-h-9 gap-1 px-2 text-xs" aria-haspopup="menu" onclick={openModerationMenu}>
                <Ellipsis size={15} />
                {additionalSection?.label ?? '更多'}
              </button>
            </div>
          {/if}
        </header>
        <div class="mt-3 rounded-xl border border-line bg-panel p-4 max-md:p-3">
          {#if showModGate}
            <ForumModGate
              status={!data.forums.loaded || (forumNeedsVerify && modVerifyStatus === 'loading') ? 'checking' : forumNeedsVerify && modVerifyStatus === 'done' ? 'denied' : 'unverified'}
              error={modVerifyError}
              onRetry={() => runVerifyMod(effectiveFid, true)}
              onBackToFeed={backToFeed}
            />
          {:else if forum}
            {#if section === 'keywords'}
              <LazyView loader={loadForumKeywords} props={{ fid: forum.fid, fname: forum.fname, reload: refreshTick }} fallback="loading" />
            {:else if section === 'blocks'}
              <LazyView loader={loadForumBlocks} props={{ fid: forum.fid, reload: refreshTick }} fallback="loading" />
            {:else if section === 'appeals'}
              <LazyView loader={loadForumAppeals} props={{ fid: forum.fid, reload: refreshTick }} fallback="loading" />
            {:else if section === 'logs'}
              <LazyView loader={loadForumLogs} props={{ fid: forum.fid, reload: refreshTick }} fallback="loading" />
            {:else if section === 'patrol'}
              <LazyView loader={loadForumPatrol} props={{ forum }} fallback="loading" />
            {:else}
              <LazyView loader={loadForumMoreAdmin} props={{ forum, reload: refreshTick }} fallback="loading" />
            {/if}
          {/if}
        </div>
      </section>
    {:else}
      <ForumHeroHeader
        fid={tab.fid}
        {forum}
        tabTitle={tab.title}
        {displayFname}
        {displayAvatar}
        {displayLevel}
        {forumMetaParts}
        {userLevel}
        {managed}
        pendingAppeals={unreadAppeals}
        onOpenModeration={() => {
          const openAppeals = unreadAppeals > 0 || pendingAppeals > 0;
          if (pendingAppeals > 0) data.markForumAppealsSeen(effectiveFid);
          tab.section = openAppeals ? 'appeals' : 'blocks';
        }}
        {isFollowed}
        {localFollowed}
        {followLoading}
        {signedToday}
        {signLoading}
        coldSkeleton={showColdSkeleton}
        onOpenNewThread={openNewThread}
        onOpenSearch={openForumSearch}
        onToggleFollow={() => void toggleFollow()}
        onSignIn={() => void signInForum()}
        onOpenAnalysis={() => (analysisModalOpen = true)}
        onOpenOriginal={openOriginal}
        onRemove={(f) => void remove(f)}
      />

      <!-- 桌面双栏容器：左侧帖子流，右侧固定信息与管理卡片 -->
      <div class="flex items-start gap-4 max-md:block">
        <div class="min-w-0 flex-1 overflow-x-clip rounded-xl border border-line bg-panel px-5 pb-4 max-md:rounded-none max-md:border-x-0 max-md:border-b-0 max-md:px-3.5 max-md:pb-2">
          <ForumSectionBar
            {goodOnly}
            {isHotTab}
            {isLatestTab}
            {customNavTabs}
            {sort}
            {goodClassifies}
            {goodClassId}
            onSelectGoodTab={selectGoodTab}
            onSelectHotTab={selectHotTab}
            onSelectLatestTab={selectLatestTab}
            onSelectSort={(next) => {
              latestSort = next;
              sort = next;
              savePref('feed.sort', next);
            }}
            onSelectGoodClass={(id) => (goodClassId = id)}
            onCustomNavTab={(nt) => {
              goodOnly = false;
              goodClassId = 0;
              activeNavTab = nt;
            }}
          />

          <Feed
            fid={tab.fid}
            fname={effectiveFname}
            {sort}
            {goodOnly}
            cid={goodClassId}
            tabId={activeNavTab?.tab_id ?? 0}
            tabType={activeNavTab?.tab_type ?? 0}
            tabName={activeNavTab?.tab_name ?? ''}
            isGeneralTab={Boolean(activeNavTab?.is_general_tab)}
            reload={refreshTick}
            {scroller}
            onmeta={(m) => {
              feedMeta = m;
              if (m.good_classifies?.length) goodClassifies = m.good_classifies;
              if (m.nav_tabs?.length) navTabs = m.nav_tabs;
              if (m.user_level) userLevel = m.user_level;
            }}
            onresolved={(resolvedFid, resolvedFname) => {
              if (tab.fid <= 0 && resolvedFid > 0) {
                workspace.resolveForumTabFid(tab.id, resolvedFid, resolvedFname);
              }
            }}
          />
        </div>

        <ForumInfoRail
          {forum}
          {displayFname}
          {managed}
          onSelectPatrol={() => (tab.section = 'patrol')}
          onSelectKeywords={() => (tab.section = 'keywords')}
          onOpenOriginal={openOriginal}
        />
      </div>
    {/if}
  </div>
</PullToRefresh>

{#if (forum || displayFname) && section === 'feed'}
  <button
    type="button"
    class="fixed right-4 bottom-[calc(70px+env(safe-area-inset-bottom))] z-20 flex size-12 items-center justify-center rounded-full bg-accent text-white shadow-lg shadow-accent/25 transition-transform active:scale-95 md:hidden"
    aria-label="发帖"
    data-testid="forum-fab-new-thread"
    onclick={openNewThread}
  >
    <Plus size={22} strokeWidth={2.25} />
  </button>
{/if}

{#if newThreadOpen}
  <NewThreadModal
    fid={tab.fid}
    fname={displayFname}
    accountId={forum?.managed_by_account_id ?? data.defaultAccount?.id ?? null}
    onclose={() => (newThreadOpen = false)}
    oncreated={handleThreadCreated}
  />
{/if}

{#if analysisModalOpen && forum}
  <LazyView
    loader={loadAnalysisProfileModal}
    props={{ forum, onclose: () => (analysisModalOpen = false) }}
    fallback="none"
  />
{/if}
