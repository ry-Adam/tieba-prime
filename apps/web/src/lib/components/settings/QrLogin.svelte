<script lang="ts">
  import Check from 'lucide-svelte/icons/check';
  import Download from 'lucide-svelte/icons/download';
  import LoaderCircle from 'lucide-svelte/icons/loader-circle';
  import RotateCw from 'lucide-svelte/icons/rotate-cw';
  import Smartphone from 'lucide-svelte/icons/smartphone';
  import { saveBlob } from '$lib/actions';
  import { api, ApiError, errorText, mediaStreamUrl } from '$lib/api';
  import { mobile } from '$lib/mobile-bridge';
  import { ui } from '$lib/stores/ui.svelte';
  import type { Account, QrLoginSession } from '$lib/types';
  import { createTimeoutSignal } from '$lib/utils/fetch';
  import { imageUrl } from '$lib/utils/links';
  import State from '../ui/State.svelte';

  const QR_TTL_SECONDS = 180;
  const POLL_WAIT_MS = 1600;
  const POLL_SCANNED_MS = 800;

  let { onsuccess }: { onsuccess: (account: Account) => void | Promise<void> } = $props();

  let session = $state<QrLoginSession | null>(null);
  let error = $state<string | null>(null);
  let generation = $state(0);
  let imageLoaded = $state(false);
  let imageFailed = $state(false);
  let remaining = $state(QR_TTL_SECONDS);
  let timedOut = $state(false);
  let syncing = $state(false);
  let savingQr = $state(false);

  async function saveQrImage() {
    if (!image || savingQr) return;
    savingQr = true;
    try {
      const reqTimeout = createTimeoutSignal(30_000);
      let blob: Blob;
      try {
        const res = await fetch(image, { signal: reqTimeout.signal });
        if (!res.ok) throw new Error('下载失败');
        blob = await res.blob();
      } finally {
        reqTimeout.cleanup();
      }
      const location = await saveBlob(
        `tieba-login-qr-${Date.now()}.png`,
        blob,
        blob.type || 'image/png',
      );
      ui.toast(
        location
          ? `二维码已保存到${location}，可在贴吧 App 相册扫一扫`
          : '二维码已保存，可在贴吧 App 相册扫一扫',
        'success',
      );
    } catch {
      const a = document.createElement('a');
      a.href = image;
      a.download = `tieba-login-qr-${Date.now()}.png`;
      a.target = '_blank';
      a.rel = 'noopener noreferrer';
      a.click();
      ui.toast('已打开二维码图片，可长按保存到相册', 'info');
    } finally {
      savingQr = false;
    }
  }

  const image = $derived.by(() => {
    const raw = (session?.qr_url ?? '').trim();
    if (!raw) return '';
    if (raw.startsWith('data:image/')) return raw;
    const normalized = raw.startsWith('//')
      ? `https:${raw}`
      : /^https?:\/\//i.test(raw)
        ? raw
        : `https://${raw}`;
    // 经由本地 /api/media/stream 代理加载百度二维码：
    // 避免 Android WebView / 浏览器 CORS 拦断「保存二维码」fetch()，确保能调用原生 MediaStore 保存到相册。
    try {
      const host = new URL(normalized).hostname.toLowerCase();
      if (host === 'baidu.com' || host.endsWith('.baidu.com')) {
        return mediaStreamUrl(normalized);
      }
    } catch {
      // 回落 imageUrl
    }
    return imageUrl(normalized);
  });
  const expired = $derived(timedOut || session?.status === 'expired' || session?.status === 'failed');
  const scanned = $derived(!expired && (session?.status === 'scanned' || syncing));
  const step = $derived(syncing ? 3 : session?.status === 'scanned' ? 2 : 1);

  const countdownText = $derived.by(() => {
    const mins = Math.floor(remaining / 60);
    const secs = String(remaining % 60).padStart(2, '0');
    return `${mins}:${secs}`;
  });

  const STEPS = [
    { index: 1, label: '扫码' },
    { index: 2, label: '手机确认' },
    { index: 3, label: '同步账号与贴吧' },
  ] as const;

  function refresh() {
    generation += 1;
  }

  $effect(() => {
    void generation;
    let alive = true;
    let pollTimer: ReturnType<typeof setTimeout> | undefined;
    let tickTimer: ReturnType<typeof setInterval> | undefined;
    let misses = 0;

    session = null;
    error = null;
    imageLoaded = false;
    imageFailed = false;
    remaining = QR_TTL_SECONDS;
    timedOut = false;
    syncing = false;

    const stopTimers = () => {
      if (pollTimer !== undefined) clearTimeout(pollTimer);
      if (tickTimer !== undefined) clearInterval(tickTimer);
    };

    const startCountdown = () => {
      tickTimer = setInterval(() => {
        if (!alive) return;
        if (remaining <= 1) {
          remaining = 0;
          timedOut = true;
          stopTimers();
          return;
        }
        remaining -= 1;
      }, 1000);
    };

    const poll = async (sign: string) => {
      if (!alive || timedOut) return;
      let nextDelay = POLL_WAIT_MS;
      try {
        const next = await api.pollQrLogin(sign);
        if (!alive || timedOut) return;
        misses = 0;
        session = { ...next, sign, qr_url: next.qr_url || (session?.qr_url ?? '') };
        if (next.status === 'scanned') nextDelay = POLL_SCANNED_MS;
        if (next.status === 'confirmed') {
          stopTimers();
          if (!next.account) {
            error = next.message || '手机上已确认，但账号没有登录成功，请刷新二维码重试';
            return;
          }
          syncing = true;
          await onsuccess(next.account);
          return;
        }
        if (next.status === 'expired' || next.status === 'failed') {
          stopTimers();
          return;
        }
      } catch (e) {
        if (!alive || timedOut) return;
        const waiting = !(e instanceof ApiError) || e.status === 0 || e.status === 408 || e.status === 409 || e.status >= 500;
        if (!waiting || ++misses > 6) {
          stopTimers();
          error = errorText(e);
          return;
        }
        if (session?.status === 'scanned') nextDelay = POLL_SCANNED_MS;
      }
      if (alive && !timedOut) pollTimer = setTimeout(() => void poll(sign), nextDelay);
    };

    api
      .startQrLogin()
      .then((started) => {
        if (!alive) return;
        session = started;
        startCountdown();
        pollTimer = setTimeout(() => void poll(started.sign), POLL_WAIT_MS);
      })
      .catch((e: unknown) => {
        if (alive) error = errorText(e);
      });

    return () => {
      alive = false;
      stopTimers();
    };
  });
</script>

<div class="flex flex-col items-center">
  <!-- 3 步登录进度 -->
  <ol class="{ui.shortViewport ? 'mb-2.5' : 'mb-4'} flex w-full items-center justify-center gap-1.5 text-xs" aria-label="扫码登录进度">
    {#each STEPS as item, i (item.index)}
      <li class="flex items-center gap-1.5">
        <span
          class="flex size-5 shrink-0 items-center justify-center rounded-full font-medium tabular-nums transition-colors {step > item.index
            ? 'bg-ok-soft text-ok-text'
            : step === item.index
              ? 'bg-accent text-accent-ink'
              : 'bg-sunken text-ink-3'}"
        >
          {#if step > item.index}<Check size={12} />{:else}{item.index}{/if}
        </span>
        <span class="whitespace-nowrap {step === item.index ? 'font-medium text-ink' : step > item.index ? 'text-ok-text' : 'text-ink-3'}">{item.label}</span>
        {#if i < STEPS.length - 1}<span class="mx-0.5 text-ink-3" aria-hidden="true">→</span>{/if}
      </li>
    {/each}
  </ol>

  {#if error}
    <div class="w-full py-4">
      <State compact text={error} retry={refresh} />
    </div>
  {:else}
    <div class="flex w-full {ui.shortViewport ? 'flex-row items-center justify-center gap-4' : 'flex-col items-center'}">
      <!-- 二维码加载完成前使用主题底色占位，加载后铺白底静区确保深色模式下也能顺畅扫码；横屏自动改左右排布防止底部被裁切 -->
      <div
        class="relative flex shrink-0 items-center justify-center rounded-xl border border-line shadow-xs transition-colors {image && imageLoaded && !imageFailed
          ? 'bg-white'
          : 'bg-sunken'} {ui.shortViewport ? 'size-28 p-2' : 'size-52 p-3'}"
      >
        {#if imageFailed}
          <span class="px-3 text-center text-xs text-ink-2">二维码加载失败</span>
        {:else if image}
          {#if !imageLoaded}
            <div class="absolute inset-0 flex items-center justify-center" aria-label="正在加载二维码">
              <LoaderCircle size={22} class="animate-spin text-ink-3" />
            </div>
          {/if}
          <img
            src={image}
            alt="百度贴吧登录二维码"
            data-testid="qr-image"
            referrerpolicy="no-referrer"
            onload={() => (imageLoaded = true)}
            onerror={() => (imageFailed = true)}
            class="size-full transition-opacity {!imageLoaded ? 'opacity-0' : expired || scanned ? 'opacity-15' : 'opacity-100'}"
          />
        {:else}
          <State compact loading />
        {/if}

        {#if expired || imageFailed}
          <div class="absolute inset-0 flex flex-col items-center justify-center gap-2 rounded-xl bg-white/85 px-3 text-center dark:bg-panel/90">
            <button type="button" class="btn btn-primary" data-testid="qr-refresh-btn" onclick={refresh}>
              <RotateCw size={14} />刷新二维码
            </button>
          </div>
        {:else if syncing}
          <div class="absolute inset-0 flex flex-col items-center justify-center gap-2 rounded-xl bg-white/90 px-3 text-center text-[#1b2230]">
            <LoaderCircle size={24} class="animate-spin text-[#2b66d3]" />
            <span class="text-xs font-medium">正在同步账号与贴吧…</span>
          </div>
        {:else if scanned}
          <div class="absolute inset-0 flex flex-col items-center justify-center gap-2 rounded-xl bg-white/88 px-3 text-center text-[#1b2230]">
            <span class="flex size-10 items-center justify-center rounded-full bg-[#e4f4eb] text-[#1f7349]">
              <Smartphone size={20} />
            </span>
            <span class="text-xs font-medium">已扫码，请在手机上确认</span>
          </div>
        {/if}
      </div>

      <div class="flex flex-col {ui.shortViewport ? 'min-w-0 flex-1 items-start gap-1.5 text-left' : 'mt-3.5 items-center gap-1.5 text-center'}">
        <p class="text-sm text-ink-2 text-pretty" role="status" data-testid="qr-status">
          {#if syncing}
            登录已确认，正在同步你的账号和贴吧…
          {:else if expired}
            {session?.message || '二维码已失效，点击上方刷新后重新扫码'}
          {:else if scanned}
            请在百度或百度贴吧 App 中点击「确认登录」
          {:else if mobile.available}
            可用另一台设备扫码，或保存后在贴吧相册扫一扫
          {:else}
            打开百度或百度贴吧 App 扫一扫
          {/if}
        </p>

        {#if !expired && !syncing && image && !imageFailed}
          <div class="flex flex-wrap items-center gap-2.5 text-xs text-ink-3 {ui.shortViewport ? 'justify-start' : 'justify-center'}">
            <span class="tabular-nums {remaining <= 30 ? 'font-medium text-warn-text' : ''}" data-testid="qr-countdown">
              有效期 {countdownText}
            </span>
            <button type="button" class="link inline-flex min-h-9 max-md:min-h-10 items-center gap-1 px-2.5 py-1.5 text-xs" onclick={refresh}>
              <RotateCw size={12} />换一张
            </button>
            {#if mobile.available}
              <button
                type="button"
                class="btn btn-quiet min-h-9 max-md:min-h-10 gap-1 px-3 text-xs"
                data-testid="qr-save-btn"
                disabled={savingQr}
                onclick={() => void saveQrImage()}
              >
                <Download size={12} />{savingQr ? '保存中…' : '保存二维码'}
              </button>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  {/if}
</div>
