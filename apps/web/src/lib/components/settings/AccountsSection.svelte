<script lang="ts">
  import Ellipsis from 'lucide-svelte/icons/ellipsis';
  import Globe from 'lucide-svelte/icons/globe';
  import KeyRound from 'lucide-svelte/icons/key-round';
  import LogIn from 'lucide-svelte/icons/log-in';
  import QrCode from 'lucide-svelte/icons/qr-code';
  import RotateCw from 'lucide-svelte/icons/rotate-cw';
  import RefreshCw from 'lucide-svelte/icons/refresh-cw';
  import Star from 'lucide-svelte/icons/star';
  import Trash2 from 'lucide-svelte/icons/trash-2';
  import Brush from 'lucide-svelte/icons/brush';
  import X from 'lucide-svelte/icons/x';
  import { openWebUrl, webUrl } from '$lib/actions';
  import { api, errorText } from '$lib/api';
  import { desktop, webSpaceOf } from '$lib/desktop-bridge';
  import { mobile } from '$lib/mobile-bridge';
  import { connection } from '$lib/stores/connection.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { progress } from '$lib/stores/progress.svelte';
  import { upsert } from '$lib/stores/resource.svelte';
  import { swrCache } from '$lib/stores/swr-cache';
  import { ui } from '$lib/stores/ui.svelte';
  import type { Account } from '$lib/types';
  import { displayName } from '$lib/utils/format';
  import { accountHealth, accountRole } from '$lib/utils/labels';
  import Avatar from '../ui/Avatar.svelte';
  import Badge from '../ui/Badge.svelte';
  import LazyView from '../shell/LazyView.svelte';

  const loadSignSettings = () => import('$lib/components/sign/SignSettingsCard.svelte');
  const loadAccountCleanup = () => import('./AccountCleanupModal.svelte');
  let cleanupOpen = $state(false);
  import { openMenu } from '../ui/Menu.svelte';
  import State from '../ui/State.svelte';
  import Section from './Section.svelte';

  /** 手机壳的登录结果只写进这台设备上的服务，连着云端时走扫码或粘贴凭据 */
  const nativeLogin = $derived(mobile.available && connection.mode === 'local');
  const canWebLogin = $derived(desktop.available || nativeLogin);

  const syncLines = $derived(
    data.accounts.value
      .map((a) => ({ id: a.id, text: progress.forumSyncText(a.id), done: progress.forumSync?.done ?? false }))
      .filter((x) => x.text),
  );

  async function check(account: Account) {
    try {
      const result = await api.checkAccount(account.id);
      data.accounts.value = upsert(data.accounts.value, result);
      ui.toast(`${displayName(result)}：${accountHealth[result.health].label}`, result.health === 'active' ? 'success' : 'danger');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }

  async function syncForums(account: Account) {
    progress.beginManualForumSync(account.id);
    try {
      await api.syncForums(account.id);
      ui.toast('已开始同步关注贴吧与吧务身份', 'info');
    } catch (e) {
      progress.dismissForumSync();
      ui.toast(errorText(e), 'danger');
    }
  }

  function accountPrimaryTitle(account: Account): string {
    return account.nick_name || account.user_name || account.label || displayName(account);
  }

  function accountSourceLabel(account: Account): string | null {
    const primary = accountPrimaryTitle(account);
    const label = account.label?.trim();
    return label && label !== primary ? label : null;
  }

  async function setDefault(account: Account) {
    try {
      await api.updateAccount(account.id, { is_default: true });
      await data.accounts.load();
      data.resetForAccountSwitch(account.id);
      void data.loadForumsAndReminders(true);
      void data.loadMessageSummary({ accountId: account.id, forceRefresh: true });
      void data.loadSignForums(true);
      ui.toast(`已将 ${accountPrimaryTitle(account)} 设为默认账号`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }

  function relogin(account: Account) {
    ui.openLogin({
      tab: canWebLogin && nativeLogin ? 'web' : 'qr',
      role: account.role,
      label: account.label || undefined,
      isDefault: account.is_default,
      title: `重新登录 ${accountPrimaryTitle(account)}`,
    });
  }

  function roleSubtitle(account: Account): string {
    if (account.role === 'crawler') return '巡检备用号';
    if (account.role === 'moderator') {
      if (account.label?.includes('备用')) return '吧务备用号';
      return account.is_default ? '吧务主号' : '吧务备用号';
    }
    return accountRole[account.role].label;
  }

  async function remove(account: Account) {
    const { ok } = await ui.ask({
      title: `移除账号 ${accountPrimaryTitle(account)}？`,
      body: '使用这个账号的巡检和循封会停止工作。',
      okLabel: '移除',
      danger: true,
    });
    if (!ok) return;
    try {
      await api.deleteAccount(account.id);
      void desktop.clearAccountSession?.(webSpaceOf(account))?.catch((e) => console.warn('[桌面桥接]', e));
      if (swrCache.scope === account.id) swrCache.clear();
      data.accounts.value = data.accounts.value.filter((a) => a.id !== account.id);
      const nextScope = data.defaultAccount?.id ?? 'guest';
      data.resetForAccountSwitch(nextScope);
      void data.loadForumsAndReminders(true);
      if (data.accounts.value.length > 0) {
        void data.loadMessageSummary({ forceRefresh: true });
        void data.loadSignForums(true);
      }
      ui.toast(`已移除 ${accountPrimaryTitle(account)}`, 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    }
  }
</script>

<Section title="贴吧账号">
  {#if data.accounts.error && !data.accounts.value.length}<State compact text={data.accounts.error} retry={() => data.accounts.load()} />
  {:else if !data.accounts.loaded}<State compact loading />
  {:else}
    <ul class="card mb-4 divide-y divide-line empty:hidden">
      {#each data.accounts.value as account (account.id)}
      {const invalid = $derived(account.health === 'expired')}
        {const primaryTitle = $derived(accountPrimaryTitle(account))}
        {const sourceLabel = $derived(accountSourceLabel(account))}
        <li class="flex flex-wrap items-center gap-3 px-4 py-3 max-sm:flex-col max-sm:items-start">
          <div class="flex w-full min-w-0 flex-1 items-center gap-3">
            <Avatar src={account.avatar_url} name={primaryTitle} seed={account.id} size={40} />
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-1.5">
                <span class="truncate font-medium text-ink">{primaryTitle}</span>
                {#if account.is_svip}
                  <span class="svip-badge" data-testid="account-svip-badge">SVIP</span>
                {/if}
                {#if account.is_default}<Badge tone="info">默认</Badge>{/if}
                <Badge tone={accountHealth[account.health].tone}>{accountHealth[account.health].label}</Badge>
              </div>
              <div class="mt-0.5 flex flex-wrap items-center gap-x-2.5 gap-y-0.5 text-xs leading-snug text-ink-3">
                <span>{roleSubtitle(account)}</span>
                {#if sourceLabel}
                  <span class="truncate">{sourceLabel}</span>
                {/if}
                <span class="whitespace-nowrap tabular-nums">可封 {account.max_block_days} 天</span>
                {#if !account.has_stoken}
                  <span class="text-danger-text">缺部分登录信息，吧务后台不可用</span>
                {/if}
              </div>
            </div>
          </div>
          <div class="flex shrink-0 items-center gap-1 max-sm:w-full max-sm:justify-end">
            {#if invalid}
              <button
                type="button"
                class="btn btn-primary"
                data-testid="account-relogin-btn"
                onclick={() => relogin(account)}
              >
                <LogIn size={14} />重新登录
              </button>
            {/if}
            <button
              class="btn btn-quiet btn-icon"
              aria-label="{displayName(account)} 的更多操作"
              onclick={(e) =>
                openMenu(e, [
                  ...(!account.is_default ? [{ label: '设为默认', icon: Star, run: () => void setDefault(account) }] : []),
                  { label: '检测状态', icon: RotateCw, run: () => void check(account) },
                  { label: '同步关注贴吧', icon: RefreshCw, run: () => void syncForums(account) },
                  { label: '用这个账号打开贴吧网页', icon: Globe, run: () => openWebUrl(webUrl.home, webSpaceOf(account), '百度贴吧') },
                  { label: '移除账号', icon: Trash2, danger: true, separated: true, run: () => void remove(account) },
                ])}
            >
              <Ellipsis size={16} />
            </button>
          </div>
        </li>
      {/each}
    </ul>
    <div class="flex flex-wrap gap-2 max-md:grid max-md:grid-cols-2 max-md:gap-2">
      <button type="button" class="btn btn-primary max-md:w-full max-md:justify-center" data-testid="accounts-login-qr" onclick={() => ui.openLogin({ tab: 'qr' })}>
        <QrCode size={15} />扫码登录
      </button>
      {#if canWebLogin}
        <button type="button" class="btn max-md:w-full max-md:justify-center" data-testid="accounts-login-web" onclick={() => ui.openLogin({ tab: 'web' })}>
          <Globe size={15} />网页登录
        </button>
      {/if}
      <button type="button" class="btn btn-quiet max-md:w-full max-md:justify-center" data-testid="accounts-login-manual" onclick={() => ui.openLogin({ tab: 'manual' })}>
        <KeyRound size={15} />粘贴凭据
      </button>
      <button type="button" class="btn btn-quiet max-md:w-full max-md:justify-center" data-testid="accounts-cleanup-btn" onclick={() => (cleanupOpen = true)}>
        <Brush size={15} />账号整理
      </button>
    </div>
    {#if syncLines.length}
      <div class="mt-3 space-y-1.5">
        {#each syncLines as line (line.id)}
          <div class="flex items-center gap-2 rounded-lg border border-line bg-sunken/60 px-3 py-1.5 text-xs text-ink-2" role="status">
            <span class="min-w-0 flex-1 truncate">{line.text}</span>
            {#if line.done}
              <button type="button" class="shrink-0 text-ink-3 hover:text-ink" aria-label="收起提示" onclick={() => progress.dismissForumSync()}>
                <X size={12} />
              </button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
    <LazyView loader={loadSignSettings} fallback="none" />
  {/if}
</Section>

{#if cleanupOpen}
  <LazyView loader={loadAccountCleanup} props={{ onclose: () => (cleanupOpen = false) }} fallback="none" />
{/if}
