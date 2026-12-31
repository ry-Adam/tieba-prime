<script lang="ts">
  import { errorText } from '$lib/api';
  import { connection, type ConnectionMode } from '$lib/stores/connection.svelte';
  import Field from '../ui/Field.svelte';
  import Segmented from '../ui/Segmented.svelte';

  let mode = $state<ConnectionMode>(connection.mode);
  let url = $state(connection.cloudUrl);
  let password = $state('');
  let localToken = $state('');
  let busy = $state(false);
  let error = $state<string | null>(null);

  const changed = $derived(mode !== connection.mode || (mode === 'cloud' && url.trim().replace(/\/+$/, '') !== connection.cloudUrl));
  const locked = $derived(!changed && connection.status === 'locked');
  const localLocked = $derived(locked && mode === 'local');

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = null;
    try {
      if (localLocked) {
        await connection.applyLocalToken(localToken);
        localToken = '';
      } else if (locked) {
        await connection.login(password);
        password = '';
      } else await connection.switchTo(mode, url);
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  async function reconnectLocal() {
    busy = true;
    error = null;
    try {
      await connection.start();
      if (connection.status === 'locked') {
        error = '本机服务仍需要访问令牌，请输入后重试。';
      }
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<form class="flex flex-col gap-4" novalidate onsubmit={submit}>
  <Segmented bind:value={mode} label="连接方式" options={[{ value: 'local', label: '本机直连' }, { value: 'cloud', label: '云端服务器' }]} />
  {#if mode !== 'local'}<Field label="服务器地址"><input class="field" type="url" bind:value={url} placeholder="https://" spellcheck="false" autocapitalize="off" /></Field>{/if}
  {#if localLocked}
    <Field label="本机访问令牌">
      <input
        class="field"
        type="password"
        bind:value={localToken}
        placeholder="粘贴本机服务访问令牌"
        autocomplete="off"
        spellcheck="false"
      />
    </Field>
  {:else if locked}
    <Field label="访问密码"><input class="field" type="password" bind:value={password} autocomplete="current-password" /></Field>
  {/if}
  {#if error}<p class="text-sm text-danger-text" role="alert">{error}</p>{/if}
  {#if localLocked}
    <div class="flex flex-col gap-2">
      <button class="btn btn-primary h-10 w-full justify-center" disabled={busy || !localToken.trim()}>
        {busy ? '正在连接…' : '应用令牌并连接'}
      </button>
      <button type="button" class="btn h-9 w-full justify-center" disabled={busy} onclick={() => void reconnectLocal()}>
        重新连接本机服务
      </button>
    </div>
  {:else if changed || locked}
    <button class="btn btn-primary h-10 w-full justify-center" disabled={busy || (locked && !password) || (mode === 'cloud' && !url.trim())}>{busy ? '正在连接…' : locked ? '登录' : '连接'}</button>
  {/if}
</form>
