<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { uniqueKey } from '$lib/utils/dedupe';
  import { isImeComposing, lockScrollBleed } from '$lib/utils/keyboard';
  import Archive from 'lucide-svelte/icons/archive';
  import ArrowRight from 'lucide-svelte/icons/arrow-right';
  import Bookmark from 'lucide-svelte/icons/bookmark';
  import FileText from 'lucide-svelte/icons/file-text';
  import Globe from 'lucide-svelte/icons/globe';
  import Hash from 'lucide-svelte/icons/hash';
  import History from 'lucide-svelte/icons/history';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import Search from 'lucide-svelte/icons/search';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import Sparkles from 'lucide-svelte/icons/sparkles';
  import UserRound from 'lucide-svelte/icons/user-round';
  import { openForumByName, openWebUrl } from '$lib/actions';
  import { api } from '$lib/api';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { ThreadSearchResultItem, UserSearchItem } from '$lib/types';
  import { displayName, forumTitle, fullTime } from '$lib/utils/format';
  import type { IconType } from '$lib/utils/icon';
  import { userMatchKind } from '$lib/utils/labels';
  import { readIntent, webUrl } from '$lib/utils/links';
  import Avatar from '../ui/Avatar.svelte';
  import Badge from '../ui/Badge.svelte';
  import { NAV } from './nav';
  import { tabIcon } from './tab-icon';

  interface Item {
    id: string;
    label: string;
    hint?: string;
    badge?: string;
    icon?: IconType;
    user?: UserSearchItem;
    run: () => void;
  }

  type Mode = 'nav' | 'forum_search' | 'global_search' | 'local_archive';
  const MODES: Array<{ value: Mode; label: string }> = [
    { value: 'nav', label: '跳转贴吧' },
    { value: 'forum_search', label: '本吧搜帖' },
    { value: 'global_search', label: '全站搜帖' },
    { value: 'local_archive', label: '本地存档' },
  ];

  const id = $props.id();
  let dialog: HTMLDialogElement;
  let mode = $state<Mode>('nav');
  let query = $state('');
  /** 用户自己挑中的那一项；没挑过时跟着第一项走，结果刷新也不会错位 */
  let picked = $state<string | null>(null);
  let userHits = $state<UserSearchItem[]>([]);
  let threadHits = $state<ThreadSearchResultItem[]>([]);
  let searchingThreads = $state(false);
  /** 已经拿到用户结果的那个关键词 */
  let settledQuery = $state('');
  /** 结果还没回来就按了回车：记下来，等结果到了再打开第一项 */
  let enterQueued = $state(false);

  const activeForum = $derived(workspace.active?.kind === 'forum' ? data.forum(workspace.active.fid) ?? null : null);

  function cycleMode(dir: 1 | -1 = 1) {
    const idx = MODES.findIndex((m) => m.value === mode);
    mode = MODES[(idx + dir + MODES.length) % MODES.length].value;
    picked = null;
  }

  let threadSeq = 0;
  $effect(() => {
    const q = query.trim();
    const curMode = mode;
    const fid = curMode === 'forum_search' ? activeForum?.fid : undefined;
    if (curMode === 'nav' || !q) {
      threadHits = [];
      searchingThreads = false;
      return;
    }
    const mine = ++threadSeq;
    const timer = setTimeout(() => {
      searchingThreads = true;
      const req =
        curMode === 'local_archive'
          ? api.searchArchivedThreads({ q, limit: 30 })
          : api.searchThreads({ q, fid, sort: 'relevance', page: 1 });
      void req
        .then((res) => {
          if (mine === threadSeq) threadHits = res.items;
        })
        .catch(() => {
          if (mine === threadSeq) threadHits = [];
        })
        .finally(() => {
          if (mine === threadSeq) searchingThreads = false;
        });
    }, 240);
    return () => clearTimeout(timer);
  });
  let slow = $state(false);
  let searchSeq = 0;

  const close = () => (ui.paletteOpen = false);

  const clip = (text: string, max = 24) => (text.length > max ? `${text.slice(0, max)}…` : text);

  const userCandidateItems = $derived<Item[]>(
    userHits.slice(0, 6).map((u) => ({
      id: `u-${u.portrait}`,
      label: displayName(u),
      user: u,
      run: () => {
        data.seedUser({
          portrait: u.portrait,
          nick_name: u.nick_name,
          user_name: u.user_name,
          avatar_url: u.avatar_url,
          ip_location: u.ip_location,
        });
        ui.openProfile(u.portrait);
      },
    })),
  );

  const shouldSearchUsers = $derived.by(() => {
    if (mode !== 'nav') return false;
    const trimmed = query.trim();
    if (!trimmed) return false;
    const intent = readIntent(trimmed);
    if (!intent) return false;
    if (intent.kind === 'text') return trimmed.length >= 1;
    if (intent.kind === 'user') return /^tb\.1\./i.test(trimmed) || /^\d{5,}$/.test(trimmed) || trimmed.length <= 40;
    return false;
  });

  const searchingUsers = $derived(shouldSearchUsers && settledQuery !== query.trim());
  // 很快就有结果时不闪加载圈
  $effect(() => {
    slow = false;
    if (!searchingUsers) return;
    const timer = setTimeout(() => (slow = true), 300);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const trimmed = query.trim();
    untrack(() => {
      picked = null;
      enterQueued = false;
      // 只有接着往下打字时旧结果才还有参考价值
      if (!trimmed || !shouldSearchUsers || !settledQuery || !trimmed.startsWith(settledQuery)) {
        userHits = [];
        settledQuery = '';
      }
    });
    const mine = ++searchSeq;
    if (!shouldSearchUsers || !trimmed) return;
    const timer = setTimeout(() => {
      api
        .searchUsers(trimmed)
        .then((res) => {
          if (mine !== searchSeq) return;
          userHits = res.items ?? [];
        })
        .catch(() => {
          if (mine === searchSeq) userHits = [];
        })
        .finally(() => {
          if (mine !== searchSeq) return;
          settledQuery = trimmed;
          if (enterQueued) void tick().then(() => mine === searchSeq && enterQueued && choose(items[cursor]));
        });
    }, 240);
    return () => clearTimeout(timer);
  });

  const knownForum = (text: string) => data.forums.value.find((f) => f.fname.replace(/吧$/, '') === text.trim().replace(/吧$/, ''));

  const items = $derived.by<Item[]>(() => {
    if (mode !== 'nav') {
      const q = query.trim();
      if (!q) return [];
      const isArchive = mode === 'local_archive';
      return threadHits.map((t) => ({
        id: `thread:${t.tid}`,
        label: t.title || '（无标题）',
        hint: isArchive
          ? `${forumTitle(t.fname)} · ${t.created_at ? fullTime(t.created_at) : t.author_name}`
          : `${forumTitle(t.fname)} · ${t.author_name}`,
        badge: isArchive || t.source === 'local' ? '本地' : undefined,
        icon: isArchive ? Archive : FileText,
        run: () => {
          close();
          workspace.openThread({ tid: t.tid, fid: t.fid, title: t.title });
        },
      }));
    }
    const intent = readIntent(query);
    const needle = query.trim().toLowerCase();
    const forums: Item[] = data.forums.value
      .filter((f) => !needle || f.fname.toLowerCase().includes(needle.replace(/吧$/, '')))
      .slice(0, needle ? 6 : 5)
      .map((f) => ({
        id: `f${f.fid}`,
        label: forumTitle(f.fname),
        hint: f.bawu_role === 'none' ? '贴吧' : '我管理的吧',
        icon: f.bawu_role === 'none' ? Hash : ShieldCheck,
        run: () => workspace.openForum(f.fid, f.fname),
      }));
    const extraPages: Array<{ key: 'bookmarks' | 'history'; label: string; keywords: string }> = [
      { key: 'bookmarks', label: '我的收藏', keywords: '收藏 书签' },
      { key: 'history', label: '浏览历史', keywords: '历史 足迹 最近' },
    ];
    const pages: Item[] = [
      ...NAV.filter(
        (n) => !needle || n.label.includes(needle) || (n.key === 'home' && '首页'.includes(needle)),
      ).map((n) => ({
        id: `n${n.key}`,
        label: n.label,
        hint: '前往',
        icon: n.icon,
        run: () => (n.key === 'home' ? workspace.openHome() : workspace.openPage(n.key)),
      })),
      ...extraPages
        .filter((p) => !needle || p.label.includes(needle) || p.keywords.includes(needle))
        .map((p) => ({
          id: `p${p.key}`,
          label: p.label,
          hint: '前往',
          icon: p.key === 'bookmarks' ? Bookmark : History,
          run: () => workspace.openPage(p.key),
        })),
    ];
    const user = (text: string): Item => ({
      id: 'user',
      label: `查看用户「${clip(text)}」`,
      hint: '个人档案',
      icon: UserRound,
      run: () => ui.openProfile(text),
    });

    if (!intent) {
      const open = workspace.tabs
        .filter((t) => t.kind !== 'home' && t.id !== workspace.activeId)
        .slice(-4)
        .map((t) => ({ id: `t${t.id}`, label: t.title, hint: '已打开', icon: tabIcon(t), run: () => workspace.activate(t.id) }));
      return [...forums, ...open.filter((t) => !forums.some((f) => f.label === t.label)), ...pages];
    }
    switch (intent.kind) {
      case 'thread':
        return [
          { id: 'thread', label: `打开帖子 ${intent.tid}`, hint: '帖子', icon: FileText, run: () => workspace.openThread(intent) },
          { id: 'web', label: '在贴吧网页版打开', hint: '网页', icon: Globe, run: () => openWebUrl(webUrl.thread(intent.tid, intent.pid)) },
        ];
      case 'forum':
        return [{ id: 'forum', label: `进入${forumTitle(intent.fname)}`, hint: '贴吧', icon: Hash, run: () => openForumByName(intent.fname) }];
      case 'web':
        return [{ id: 'web', label: `打开网页 ${clip(intent.url, 40)}`, hint: '网页', icon: Globe, run: () => openWebUrl(intent.url) }];
      case 'user': {
        const list: Item[] = [...userCandidateItems, user(intent.query)];
        if (/^\d+$/.test(intent.query)) {
          list.push({
            id: 'tid',
            label: `打开帖子 ${intent.query}`,
            hint: '帖子',
            icon: FileText,
            run: () => workspace.openThread({ tid: Number(intent.query) }),
          });
        }
        return list;
      }
      case 'text': {
        const text = intent.text;
        const exact = knownForum(text);
        const lowered = text.toLowerCase();
        const exactPages = pages.filter((p) => p.label.toLowerCase() === lowered);
        const otherPages = pages.filter((p) => p.label.toLowerCase() !== lowered);
        const go: Item = { id: 'goto', label: `进入${forumTitle(clip(text))}`, hint: '贴吧', icon: ArrowRight, run: () => openForumByName(text) };
        const named = /.吧$/.test(text);
        const hasUsers = userCandidateItems.length > 0;
        return [
          ...exactPages,
          ...forums.filter((f) => f.id === `f${exact?.fid}`),
          ...userCandidateItems,
          ...(named && !exact && !hasUsers ? [go] : []),
          ...forums.filter((f) => f.id !== `f${exact?.fid}`),
          ...otherPages,
          ...(!exact && (!named || hasUsers) ? [go] : []),
          user(text),
          {
            id: 'search-in-app',
            label: data.searchForumScope
              ? `在${forumTitle(data.searchForumScope.fname)}内搜索「${clip(text)}」`
              : `搜索帖子「${clip(text)}」`,
            hint: data.searchForumScope ? '吧内搜索' : '全站搜索',
            icon: Search,
            run: () => {
              data.searchQuery = text;
              workspace.openPage('search');
            },
          },
          { id: 'search', label: `在贴吧网页搜索「${clip(text)}」`, hint: '网页', icon: Globe, run: () => openWebUrl(webUrl.search(text)) },
          {
            id: 'ask',
            label: `问助手「${clip(text)}」`,
            hint: '助手',
            icon: Sparkles,
            run: () => {
              ui.askAssistant(text);
            },
          },
        ];
      }
    }
  });

  $effect(() => {
    dialog.showModal();
    return ui.pushLayer('palette', close);
  });

  const cursor = $derived(Math.max(0, items.findIndex((item) => item.id === picked)));

  function choose(item: Item | undefined) {
    if (!item) return;
    close();
    item.run();
  }

  function onkeydown(event: KeyboardEvent) {
    if (isImeComposing(event)) {
      if (event.key === 'Enter' || event.keyCode === 13) event.preventDefault();
      return;
    }
    if (event.key === 'Tab') {
      event.preventDefault();
      cycleMode(event.shiftKey ? -1 : 1);
      return;
    }
    if (!items.length) return;
    const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
    if (step) {
      event.preventDefault();
      const next = (cursor + step + items.length) % items.length;
      picked = items[next].id;
      enterQueued = false;
      document.getElementById(`${id}-${next}`)?.scrollIntoView({ block: 'nearest' });
    } else if (event.key === 'Enter') {
      event.preventDefault();
      // 还在找同名用户时，第一项只是猜测，不能急着跳进一个可能不存在的吧。
      // 自己挑过的、写明了「…吧」的、已在列表里的贴吧都是明确意图，直接打开。
      const text = query.trim();
      const guessing = searchingUsers && picked === null && readIntent(text)?.kind === 'text' && !/.吧$/.test(text) && !knownForum(text);
      if (guessing) enterQueued = true;
      else choose(items[cursor]);
    }
  }
</script>

<dialog
  bind:this={dialog}
  aria-label="万能直达"
  class="vv-dialog-center mx-auto mt-[min(12dvh,calc(var(--vvh,100dvh)*0.06))] mb-auto max-h-[calc(var(--vvh,100dvh)-2rem)] w-[calc(100vw-24px)] max-w-[600px] flex-col overflow-hidden rounded-2xl border border-line bg-raised p-0 shadow-pop open:flex dark:ring-1 dark:ring-white/[0.06] max-md:mt-[max(0.75rem,env(safe-area-inset-top,0px))]"
  oncancel={(e) => {
    e.preventDefault();
    close();
  }}
  {@attach lockScrollBleed}
  onpointerdown={(e) => {
    if (e.target === dialog) close();
  }}
>
  <div role="tablist" aria-label="搜索模式" class="no-bar flex shrink-0 items-center gap-1.5 overflow-x-auto whitespace-nowrap border-b border-line px-4 pt-2.5 pb-2 max-sm:px-3">
    {#each MODES as opt (opt.value)}
      <button
        type="button"
        role="tab"
        aria-selected={mode === opt.value}
        class="shrink-0 whitespace-nowrap rounded-full px-2.5 py-1 text-xs transition-colors max-sm:px-2 pointer-coarse:min-h-10 {mode === opt.value
          ? 'bg-accent-soft font-medium text-accent-text'
          : 'text-ink-3 hover:bg-hover hover:text-ink'}"
        onclick={() => {
          mode = opt.value;
          picked = null;
        }}
      >
        {opt.label}
      </button>
    {/each}
    <span class="ml-auto hidden text-[11px] text-ink-3 sm:inline">Tab 切换</span>
  </div>
  <div class="flex shrink-0 items-center gap-3 border-b border-line px-4">
    <Search size={17} class="shrink-0 text-ink-3" />
    <!-- svelte-ignore a11y_autofocus -->
    <input
      autofocus
      bind:value={query}
      {onkeydown}
      role="combobox"
      aria-expanded="true"
      aria-controls="{id}-list"
      aria-activedescendant={items.length ? `${id}-${cursor}` : undefined}
      aria-label="切换贴吧、搜索用户，或粘贴贴吧号、分享口令、主页链接"
      placeholder={mode === 'local_archive'
        ? ui.mobile ? '搜本地归档帖/回复…' : '搜索本地已归档的帖子和回复…'
        : mode === 'forum_search'
          ? activeForum
            ? `在${forumTitle(activeForum.fname)}内搜帖…`
            : ui.mobile ? '关键词搜帖（全站）' : '输入关键词搜帖（未在贴吧内，将搜索全站）'
          : mode === 'global_search'
            ? '输入关键词全站搜帖…'
            : ui.mobile ? '搜贴吧、用户或贴吧号/链接' : '切换贴吧、搜用户昵称/曾用名，或粘贴贴吧号、链接'}
      spellcheck="false"
      autocomplete="off"
      class="h-13 min-w-0 flex-1 bg-transparent text-base outline-none placeholder:truncate pointer-coarse:text-[16px]"
    />
    {#if slow || enterQueued || searchingThreads}
      <LoaderCircle size={15} class="shrink-0 animate-spin text-ink-3" aria-label="正在查找用户" data-loading-spinner="true" />
    {/if}
  </div>
  <ul id="{id}-list" role="listbox" aria-label="结果" class="scroll-y min-h-0 flex-1 max-h-[min(52dvh,calc(var(--vvh,100dvh)-9.5rem))] p-1.5">
    {#each items as item, i (uniqueKey(item.id, i))}
      <!-- 键盘操作统一由输入框处理 -->
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <li
        id="{id}-{i}"
        role="option"
        aria-selected={i === cursor}
        class="flex cursor-pointer items-center gap-3 rounded-lg px-3 {item.user ? 'py-2' : 'h-10'} {i === cursor ? 'bg-accent-soft ring-1 ring-accent/35 ring-inset' : ''}"
        onpointermove={() => (picked = item.id)}
        onclick={() => choose(item)}
      >
        {#if item.user}
          {const u = $derived(item.user)}
          {const match = $derived(userMatchKind[u.match_kind] ?? { label: '用户', tone: 'neutral' })}
          {const meta = $derived([
            u.user_name && u.user_name !== u.nick_name ? u.user_name : '',
            u.tieba_uid ? `贴吧号 ${u.tieba_uid}` : '',
            u.tb_age ? `吧龄 ${u.tb_age}${/\d$/.test(u.tb_age) ? '年' : ''}` : '',
            u.ip_location ? `IP ${u.ip_location}` : '',
          ].filter(Boolean))}
          <Avatar src={u.avatar_url} name={displayName(u)} size={32} />
          <div class="min-w-0 flex-1">
            <div class="flex items-center gap-1.5">
              <span class="truncate text-sm font-medium">{displayName(u)}</span>
              <Badge tone={match.tone}>{match.label}</Badge>
            </div>
            {#if meta.length}
              <p class="truncate text-xs text-ink-3">{meta.join(' · ')}</p>
            {/if}
            {#if u.aliases.length}
              <div class="mt-0.5 flex flex-wrap gap-1">
                {#each u.aliases.slice(0, 3) as alias (alias)}
                  <span class="rounded-sm bg-sunken px-1 text-[11px] leading-4 text-ink-2">曾用名 {alias}</span>
                {/each}
              </div>
            {/if}
          </div>
          <span class="shrink-0 text-xs text-ink-3">档案</span>
        {:else}
          {#if item.icon}<item.icon size={16} class="shrink-0 text-ink-3" />{/if}
          <span class="min-w-0 flex-1 truncate text-base">{item.label}</span>
          {#if item.badge}<Badge tone="neutral">{item.badge}</Badge>{/if}
          {#if item.hint}<span class="shrink-0 text-xs text-ink-3 tabular-nums">{item.hint}</span>{/if}
        {/if}
      </li>
    {/each}
  </ul>
  <div class="flex h-9 shrink-0 items-center gap-4 border-t border-line px-4 text-xs text-ink-3 {enterQueued ? '' : 'pointer-coarse:hidden'}">
    {#if enterQueued}<span role="status">正在查找用户，找到后自动打开…</span>
    {:else}
      <span class="flex items-center gap-1"><span class="kbd">↑</span><span class="kbd">↓</span>选择</span>
      <span class="flex items-center gap-1"><span class="kbd">Enter</span>打开</span>
      <span class="flex items-center gap-1"><span class="kbd">Esc</span>关闭</span>
    {/if}
  </div>
</dialog>
