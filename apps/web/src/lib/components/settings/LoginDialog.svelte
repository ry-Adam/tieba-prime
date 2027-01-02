<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import Eye from 'lucide-svelte/icons/eye';
  import EyeOff from 'lucide-svelte/icons/eye-off';
  import Globe from 'lucide-svelte/icons/globe';
  import KeyRound from 'lucide-svelte/icons/key-round';
  import QrCode from 'lucide-svelte/icons/qr-code';
  import ShieldCheck from 'lucide-svelte/icons/shield-check';
  import { api, errorText } from '$lib/api';
  import { desktop } from '$lib/desktop-bridge';
  import { mobile } from '$lib/mobile-bridge';
  import { connection } from '$lib/stores/connection.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui, type LoginDialogState, type LoginTab } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import type { Account, AccountRole } from '$lib/types';
  import { looksLikeCookieBundle, parseCookieCredentials } from '$lib/utils/cookies';
  import { displayName } from '$lib/utils/format';
  import { accountRole } from '$lib/utils/labels';
  import Badge from '../ui/Badge.svelte';
  import Field from '../ui/Field.svelte';
  import Modal from '../ui/Modal.svelte';
  import QrLogin from './QrLogin.svelte';

  let { options, onclose }: { options: LoginDialogState; onclose: () => void } = $props();

  const ROLES = Object.entries(accountRole) as Array<[AccountRole, (typeof accountRole)[AccountRole]]>;
  const nativeLogin = $derived(mobile.available && connection.mode === 'local');
  const canWebLogin = $derived(desktop.available || nativeLogin);
  const mobileCloudNote = $derived(mobile.available && connection.mode !== 'local');

  const initialTab = (): LoginTab => {
    if (options.tab === 'web' && !canWebLogin) return 'qr';
    if (options.tab) return options.tab;
    return mobile.available && canWebLogin ? 'web' : 'qr';
  };

  // svelte-ignore state_referenced_locally
  let tab = $state<LoginTab>(initialTab());
  // svelte-ignore state_referenced_locally
  let role = $state<AccountRole>(options.role ?? 'moderator');
  // svelte-ignore state_referenced_locally
  let label = $state(options.label ?? '');
  // svelte-ignore state_referenced_locally
  let isDefault = $state(options.isDefault ?? !data.accounts.value.length);

  let smartInput = $state('');
  let smartParsedCleared = $state(false);
  let bduss = $state('');
  let stoken = $state('');
  let showBduss = $state(false);
  let showStoken = $state(false);
  let usedBfess = $state(false);
  let busy = $state<'web' | 'manual' | null>(null);
  let manualError = $state<string | null>(null);

  const hasBduss = $derived(bduss.trim().length > 0);
  const hasStoken = $derived(stoken.trim().length > 0);
  const showCredBadges = $derived(hasBduss || hasStoken || smartInput.trim().length > 0);

  const TABS = $derived.by<Array<{ value: LoginTab; label: string; icon: typeof QrCode }>>(() => {
    const list: Array<{ value: LoginTab; label: string; icon: typeof QrCode }> = [];
    if (mobile.available && canWebLogin) {
      list.push({ value: 'web', label: '网页登录', icon: Globe });
      list.push({ value: 'qr', label: '扫码登录', icon: QrCode });
    } else {
      list.push({ value: 'qr', label: '扫码登录', icon: QrCode });
      if (canWebLogin) list.push({ value: 'web', label: '网页登录', icon: Globe });
    }
    list.push({ value: 'manual', label: '粘贴凭据', icon: KeyRound });
    return list;
  });

  $effect(() => {
    if (tab === 'web' && !canWebLogin) tab = 'qr';
  });

  function applySmartParse(raw: string, force = false) {
    if (!force && !looksLikeCookieBundle(raw)) return false;
    const parsed = parseCookieCredentials(raw);
    if (!parsed.hasBduss && !parsed.hasStoken) return false;
    if (parsed.hasBduss) {
      bduss = parsed.bduss;
      usedBfess = parsed.usedBfess;
    }
    if (parsed.hasStoken) stoken = parsed.stoken;
    manualError = null;
    return true;
  }

  function onSmartInput(value: string) {
    smartInput = value;
    manualError = null;
    if (!value.trim()) {
      smartParsedCleared = false;
      usedBfess = false;
      return;
    }
    const parsed = parseCookieCredentials(value);
    if (parsed.hasBduss) {
      bduss = parsed.bduss;
      usedBfess = parsed.usedBfess;
    }
    if (parsed.hasStoken) stoken = parsed.stoken;
    // 成功解析出凭据后立即清空原输入框，避免完整 Cookie 请求头滞留在屏幕上
    if (parsed.hasBduss || parsed.hasStoken) {
      smartInput = '';
      smartParsedCleared = true;
    }
  }

  function onBdussPaste(event: ClipboardEvent) {
    const text = event.clipboardData?.getData('text') ?? '';
    if (looksLikeCookieBundle(text) && applySmartParse(text, true)) {
      event.preventDefault();
      smartInput = '';
      smartParsedCleared = true;
    }
  }

  function onBdussInput() {
    manualError = null;
    if (looksLikeCookieBundle(bduss)) applySmartParse(bduss, true);
    else usedBfess = false;
  }

  async function finishQr(account: Account) {
    // 扫码接口默认以吧务主号保存，若用户指定了其他用途/备注或默认位，补充更新
    const patch: { label?: string; role?: AccountRole; is_default?: boolean } = {};
    if (options.role && options.role !== account.role) patch.role = options.role;
    if (options.label?.trim() && options.label.trim() !== account.label) patch.label = options.label.trim();
    if (options.isDefault && !account.is_default) patch.is_default = true;
    if (Object.keys(patch).length > 0) {
      try {
        await api.updateAccount(account.id, patch);
      } catch {
        // 账号本身已登录成功，补充元数据失败不阻断流程
      }
    }
    await Promise.allSettled([data.accounts.load(), data.forums.load()]);
    ui.toast(`${displayName(account)} 已登录`, 'success');
    onclose();
  }

  async function startWebLogin() {
    busy = 'web';
    try {
      if (nativeLogin) {
        const clearCookies = data.accounts.value.length > 0;
        if (!(await mobile.openLogin(role, clearCookies))) return;
        // 登录期间若内嵌服务经历端口/令牌轮换，先刷新连接再拉取最新账号与贴吧
        await connection.resumeCheck();
        await Promise.allSettled([data.accounts.load(), data.forums.load()]);
        ui.toast('账号已登录并同步', 'success');
        onclose();
        return;
      }
      const result = await desktop.openLogin(role);
      if (result) {
        workspace.syncWeb(result);
        ui.toast('在网页里登录后会自动同步账号', 'info');
        onclose();
      }
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      busy = null;
    }
  }

  async function saveManual() {
    const cleanBduss = bduss.trim();
    const cleanStoken = stoken.trim();
    if (!cleanBduss) {
      manualError = '请先粘贴包含 BDUSS 的登录凭据';
      return;
    }
    busy = 'manual';
    manualError = null;
    try {
      const created = await api.createAccount({
        label: label.trim() || null,
        role,
        bduss: cleanBduss,
        stoken: cleanStoken || null,
        is_default: isDefault,
      });
      await Promise.allSettled([data.accounts.load(), data.forums.load()]);
      ui.toast(`${displayName(created)} 已登录`, 'success');
      onclose();
    } catch (e) {
      // 避免把上游错误中可能夹带的原始凭据回显到界面
      const raw = errorText(e);
      manualError = raw.includes(cleanBduss) || (cleanStoken && raw.includes(cleanStoken))
        ? '账号验证没有通过，请检查凭据是否完整且未过期'
        : raw;
    } finally {
      busy = null;
    }
  }
</script>

<Modal
  title={options.title ?? '登录贴吧账号'}
  width={440}
  locked={busy !== null}
  {onclose}
>
  <div class="flex flex-col gap-4" data-testid="login-modal">
    <div
      role="tablist"
      aria-label="登录方式"
      class="grid gap-1 rounded-xl bg-sunken p-1 {TABS.length === 3 ? 'grid-cols-3' : 'grid-cols-2'}"
    >
      {#each TABS as item (item.value)}
        <button
          type="button"
          role="tab"
          aria-selected={tab === item.value}
          data-testid="login-tab-{item.value}"
          class="flex h-8 items-center justify-center gap-1.5 rounded-lg px-2 text-sm transition-colors pointer-coarse:h-9 {tab === item.value
            ? 'bg-panel font-medium text-ink shadow-xs'
            : 'text-ink-2 hover:text-ink'}"
          onclick={() => (tab = item.value)}
        >
          <item.icon size={14} class="shrink-0" />
          <span class="truncate">{item.label}</span>
        </button>
      {/each}
    </div>

    {#if tab === 'qr'}
      <QrLogin onsuccess={finishQr} />
      {#if mobileCloudNote}
        <p class="rounded-lg bg-sunken px-3 py-2 text-xs text-ink-3">
          当前连接的是云端服务，请使用扫码或粘贴凭据登录；切回本机服务后可使用应用内网页登录。
        </p>
      {/if}
    {:else if tab === 'web'}
      <div class="flex flex-col gap-4 py-1">
        <div class="flex items-start gap-3 rounded-xl border border-line bg-sunken/70 p-3.5">
          <span class="flex size-9 shrink-0 items-center justify-center rounded-lg bg-accent-soft text-accent-text">
            <ShieldCheck size={18} />
          </span>
          <div class="min-w-0">
            <p class="text-sm font-medium text-ink">登录后自动同步账号与贴吧</p>
          </div>
        </div>

        <Field label="账号用途" hint={accountRole[role].hint}>
          <Select
            class="w-full"
            title="选择账号用途"
            bind:value={role}
            options={ROLES.map(([value, info]) => ({ value, label: info.label }))}
          />
        </Field>
      </div>
    {:else}
      <div class="flex flex-col gap-3.5">
        <Field label="智能粘贴" hint="支持直接粘贴从浏览器复制的整段登录凭据文本，或直接粘贴 BDUSS" group={true}>
          {#if smartParsedCleared}
            <div
              class="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-ok/30 bg-ok-soft px-3 py-2 text-xs text-ok-text"
              data-testid="cookie-smart-cleared"
              role="status"
            >
              <span>已识别凭据，原始文本已自动清空</span>
              <button
                type="button"
                class="link shrink-0 text-xs"
                onclick={() => {
                  smartParsedCleared = false;
                  smartInput = '';
                }}
              >
                重新粘贴
              </button>
            </div>
          {:else}
            <textarea
              class="field font-mono text-xs"
              rows="3"
              data-testid="cookie-smart-input"
              value={smartInput}
              oninput={(e) => onSmartInput(e.currentTarget.value)}
              placeholder="例如：Cookie: BDUSS=...; STOKEN=..."
              spellcheck="false"
              autocomplete="off"
            ></textarea>
          {/if}
        </Field>

        {#if showCredBadges}
          <div class="flex flex-wrap items-center gap-1.5" role="status">
            {#if hasBduss}
              <Badge tone="success">{usedBfess ? '已识别 BDUSS（来自 BDUSS_BFESS）' : '已识别 BDUSS'}</Badge>
            {:else}
              <Badge tone="danger">未识别到 BDUSS</Badge>
            {/if}
            {#if hasStoken}
              <Badge tone="success">已识别 STOKEN</Badge>
            {:else if hasBduss}
              <Badge tone="warn" wrap>未含 STOKEN，普通逛吧可用、吧务功能可能受限</Badge>
            {/if}
          </div>
        {/if}

        <div class="grid gap-3">
          <Field label="BDUSS">
            <div class="flex items-center gap-1.5">
              <input
                class="field min-w-0 flex-1 font-mono text-xs"
                type={showBduss ? 'text' : 'password'}
                data-testid="bduss-input"
                bind:value={bduss}
                onpaste={onBdussPaste}
                oninput={onBdussInput}
                placeholder="也可直接粘贴整行 Cookie，会自动拆分"
                spellcheck="false"
                autocomplete="off"
              />
              <button
                type="button"
                class="btn btn-quiet btn-icon h-8 w-8 shrink-0 text-ink-3 hover:text-ink"
                aria-label={showBduss ? '隐藏 BDUSS' : '显示 BDUSS'}
                onclick={() => (showBduss = !showBduss)}
              >
                {#if showBduss}<EyeOff size={14} />{:else}<Eye size={14} />{/if}
              </button>
            </div>
          </Field>
          <Field label="STOKEN" hint="选填，吧务后台部分功能需要它">
            <div class="flex items-center gap-1.5">
              <input
                class="field min-w-0 flex-1 font-mono text-xs"
                type={showStoken ? 'text' : 'password'}
                data-testid="stoken-input"
                bind:value={stoken}
                autocomplete="off"
                placeholder="选填"
              />
              <button
                type="button"
                class="btn btn-quiet btn-icon h-8 w-8 shrink-0 text-ink-3 hover:text-ink"
                aria-label={showStoken ? '隐藏 STOKEN' : '显示 STOKEN'}
                onclick={() => (showStoken = !showStoken)}
              >
                {#if showStoken}<EyeOff size={14} />{:else}<Eye size={14} />{/if}
              </button>
            </div>
          </Field>
        </div>

        <div class="grid grid-cols-2 gap-3">
          <Field label="备注名"><input class="field" bind:value={label} placeholder="选填" /></Field>
          <Field label="用途" hint={accountRole[role].hint}>
            <Select
              class="w-full"
              title="选择账号用途"
              bind:value={role}
              options={ROLES.map(([value, info]) => ({ value, label: info.label }))}
            />
          </Field>
        </div>

        <label class="flex items-center gap-2.5 text-sm">
          <input type="checkbox" bind:checked={isDefault} />设为默认账号
        </label>

        {#if manualError}
          <p class="rounded-lg bg-danger-soft px-3 py-2 text-xs text-danger-text" role="alert">{manualError}</p>
        {/if}
      </div>
    {/if}
  </div>

  {#snippet footer()}
    {#if tab === 'web'}
      <button type="button" class="btn" disabled={busy !== null} onclick={onclose}>取消</button>
      <button type="button" class="btn btn-primary" data-testid="web-login-btn" disabled={busy !== null} onclick={startWebLogin}>
        {busy === 'web' ? '正在打开登录页…' : '打开应用内登录页'}
      </button>
    {:else if tab === 'manual'}
      <button type="button" class="btn" disabled={busy !== null} onclick={onclose}>取消</button>
      <button
        type="button"
        class="btn btn-primary"
        data-testid="manual-submit-btn"
        disabled={busy !== null || !hasBduss}
        onclick={saveManual}
      >
        {busy === 'manual' ? '正在验证…' : '验证并登录'}
      </button>
    {:else}
      <button type="button" class="btn" onclick={onclose}>关闭</button>
    {/if}
  {/snippet}
</Modal>
