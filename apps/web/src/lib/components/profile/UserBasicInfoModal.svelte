<script lang="ts">
  import ArrowLeft from 'lucide-svelte/icons/arrow-left';
  import Copy from 'lucide-svelte/icons/copy';
  import X from 'lucide-svelte/icons/x';
  import { copyText } from '$lib/actions';
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import { desktop } from '$lib/desktop-bridge';
  import { ui } from '$lib/stores/ui.svelte';
  import type { UserCard } from '$lib/types';
  import {
    cleanRealUserName,
    displayName,
    formatInvisibleCodepoints,
    hasInvisibleNickname,
    isVisuallyBlankName,
    rawNickname,
  } from '$lib/utils/format';
  import { avatarProxyUrl, imageUrl } from '$lib/utils/links';

  let {
    open = false,
    card,
    ipLocation = '',
    aliases = [],
    onclose,
  }: {
    open?: boolean;
    card: UserCard;
    ipLocation?: string;
    aliases?: string[];
    onclose: () => void;
  } = $props();

  const shownName = $derived(displayName(card));
  const realUserName = $derived(cleanRealUserName(card.user_name));
  const rawNick = $derived(rawNickname(card));
  const invisibleNick = $derived(hasInvisibleNickname(card));
  const invisibleCodepoints = $derived(invisibleNick ? formatInvisibleCodepoints(rawNick) : '');
  const sexText = $derived(card.sex === 1 ? '男' : card.sex === 2 ? '女' : '保密');
  const tbAgeText = $derived(card.tb_age ? `${card.tb_age}年` : '—');
  const tiebaUidText = $derived(card.tieba_uid > 0 ? String(card.tieba_uid) : '');
  const introText = $derived(card.intro?.trim() || '暂无签名');

  const formerAliases = $derived.by(() => {
    const extraCard = card as UserCard & { aliases?: string[]; known_aliases?: string[] };
    const merged = [...aliases, ...(extraCard.aliases ?? []), ...(extraCard.known_aliases ?? [])];
    const current = new Set(
      [rawNick.trim(), realUserName].filter((v): v is string => Boolean(v)),
    );
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside $derived.by
    const seen = new Set<string>();
    const out: string[] = [];
    for (const raw of merged) {
      if (typeof raw !== 'string') continue;
      const clean = raw.trim();
      if (!raw || current.has(clean) || seen.has(raw)) continue;
      if (isVisuallyBlankName(raw)) {
        const label = `隐形昵称 (${formatInvisibleCodepoints(raw)})`;
        if (!seen.has(label)) {
          seen.add(raw);
          seen.add(label);
          out.push(label);
        }
        continue;
      }
      if (!clean || seen.has(clean)) continue;
      seen.add(clean);
      out.push(clean);
    }
    return out;
  });

  const avatarPreviewUrl = $derived(avatarProxyUrl(card.avatar_url, 256) || imageUrl(card.avatar_url));

  function openAvatarLightbox(): void {
    if (!avatarPreviewUrl) return;
    ui.lightbox = { images: [avatarPreviewUrl], index: 0 };
  }

  $effect(() => {
    if (!open) return;
    desktop.setModal('profile-basic-info', true);
    return () => desktop.setModal('profile-basic-info', false);
  });
</script>

{#if open}
  <div
    class="fixed inset-0 z-[70] flex flex-col bg-panel md:items-center md:justify-center md:bg-scrim md:p-4"
    role="dialog"
    aria-modal="true"
    aria-label="基本资料"
    data-testid="user-basic-info-modal"
  >
    <!-- 桌面端点击遮罩关闭 -->
    <button
      type="button"
      class="hidden md:fixed md:inset-0 md:block"
      aria-label="关闭基本资料"
      tabindex="-1"
      onclick={onclose}
    ></button>

    <div
      class="relative z-10 flex h-full w-full flex-col bg-panel md:h-auto md:max-h-[85vh] md:max-w-[460px] md:overflow-hidden md:rounded-2xl md:border md:border-line md:shadow-(--shadow)"
    >
      <!-- 顶部导航栏：手机端原生返回 + 居中标题；桌面端标题 + 右上角关闭 -->
      <header class="flex h-12 shrink-0 items-center border-b border-line px-2 md:px-4">
        <button
          type="button"
          class="flex size-9 shrink-0 items-center justify-center rounded-full text-ink transition-colors hover:bg-hover pointer-coarse:size-10 md:hidden"
          aria-label="返回用户主页"
          data-testid="basic-info-back-btn"
          onclick={onclose}
        >
          <ArrowLeft size={20} />
        </button>
        <h3 class="min-w-0 flex-1 text-center text-[15px] font-semibold text-ink md:text-left">基本资料</h3>
        <span class="size-9 shrink-0 md:hidden" aria-hidden="true"></span>
        <button
          type="button"
          class="hidden size-8 shrink-0 items-center justify-center rounded-full text-ink-2 transition-colors hover:bg-hover hover:text-ink md:flex"
          aria-label="关闭"
          data-testid="basic-info-close-btn"
          onclick={onclose}
        >
          <X size={18} />
        </button>
      </header>

      <!-- 资料主体 -->
      <div class="scroll-y min-h-0 flex-1 px-5 py-6 pb-[max(24px,env(safe-area-inset-bottom))]">
        <!-- 居中大圆形头像 -->
        <div class="mb-6 flex justify-center">
          <button
            type="button"
            class="group relative rounded-full focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent disabled:cursor-default"
            disabled={!avatarPreviewUrl}
            aria-label="查看高清头像"
            data-testid="basic-info-avatar-btn"
            onclick={openAvatarLightbox}
          >
            <Avatar
              src={card.avatar_url}
              name={shownName}
              seed={card.portrait || card.user_name}
              size={84}
              priority
            />
          </button>
        </div>

        <!-- 双列资料行 -->
        <dl class="divide-y divide-line text-sm">
          <div class="flex items-center gap-3 py-3">
            <dt class="w-20 shrink-0 text-ink-3">用户名</dt>
            <dd class="min-w-0 flex-1 break-all {realUserName ? 'text-ink' : 'text-ink-3'}">
              {realUserName || '未设置（支持按用户标识直封）'}
            </dd>
            {#if realUserName}
              <button
                type="button"
                class="flex size-7 shrink-0 items-center justify-center rounded-md text-ink-3 transition-colors hover:bg-hover hover:text-ink"
                aria-label="复制用户名"
                title="复制用户名"
                onclick={() => void copyText(realUserName, '用户名已复制')}
              >
                <Copy size={14} />
              </button>
            {/if}
          </div>

          <div class="flex items-start gap-3 py-3">
            <dt class="w-20 shrink-0 pt-0.5 text-ink-3">昵称</dt>
            <dd class="min-w-0 flex-1 space-y-1 break-all">
              {#if invisibleNick}
                <p class="font-medium text-warn-text">【隐形空白字符】</p>
                <p class="font-mono text-xs text-ink-3">{invisibleCodepoints}</p>
              {:else}
                <p class="text-ink">{rawNick || '—'}</p>
              {/if}
            </dd>
            {#if rawNick}
              <button
                type="button"
                class="flex size-7 shrink-0 items-center justify-center rounded-md text-ink-3 transition-colors hover:bg-hover hover:text-ink"
                aria-label="复制昵称"
                title="复制昵称"
                onclick={() => void copyText(rawNick, '昵称已复制')}
              >
                <Copy size={14} />
              </button>
            {/if}
          </div>

          <div class="flex items-center gap-3 py-3">
            <dt class="w-20 shrink-0 text-ink-3">贴吧 ID</dt>
            <dd class="min-w-0 flex-1 tabular-nums text-ink">{tiebaUidText || '—'}</dd>
            {#if tiebaUidText}
              <button
                type="button"
                class="flex size-7 shrink-0 items-center justify-center rounded-md text-ink-3 transition-colors hover:bg-hover hover:text-ink"
                aria-label="复制贴吧 ID"
                title="复制贴吧 ID"
                onclick={() => void copyText(tiebaUidText, '贴吧 ID 已复制')}
              >
                <Copy size={14} />
              </button>
            {/if}
          </div>

          <div class="flex items-center gap-3 py-3">
            <dt class="w-20 shrink-0 text-ink-3">性别</dt>
            <dd class="min-w-0 flex-1 text-ink">{sexText}</dd>
          </div>

          <div class="flex items-center gap-3 py-3">
            <dt class="w-20 shrink-0 text-ink-3">吧龄</dt>
            <dd class="min-w-0 flex-1 tabular-nums text-ink">{tbAgeText}</dd>
          </div>

          <div class="flex items-center gap-3 py-3">
            <dt class="w-20 shrink-0 text-ink-3">IP 属地</dt>
            <dd class="min-w-0 flex-1 text-ink">{ipLocation || '—'}</dd>
          </div>

          <div class="flex items-start gap-3 py-3">
            <dt class="w-20 shrink-0 pt-0.5 text-ink-3">个性签名</dt>
            <dd class="min-w-0 flex-1 leading-relaxed break-words whitespace-pre-wrap text-ink">{introText}</dd>
          </div>

          {#if formerAliases.length > 0}
            <div class="flex items-start gap-3 py-3">
              <dt class="w-20 shrink-0 pt-0.5 text-ink-3">曾用名</dt>
              <dd class="flex min-w-0 flex-1 flex-wrap gap-1.5">
                {#each formerAliases as alias (alias)}
                  <span class="inline-flex max-w-full items-center rounded-md bg-sunken px-2 py-0.5 text-xs text-ink-2">
                    <span class="truncate">{alias}</span>
                  </span>
                {/each}
              </dd>
            </div>
          {/if}

          {#if card.portrait || card.user_id > 0}
            <div class="flex items-start gap-3 py-3">
              <dt class="w-20 shrink-0 pt-0.5 text-ink-3">用户标识</dt>
              <dd class="min-w-0 flex-1 space-y-1">
                {#if card.portrait}
                  <p class="font-mono text-xs break-all text-ink-2">{card.portrait}</p>
                {/if}
                {#if card.user_id > 0}
                  <p class="text-xs text-ink-3 tabular-nums">UID {card.user_id}</p>
                {/if}
              </dd>
              {#if card.portrait}
                <button
                  type="button"
                  class="flex size-7 shrink-0 items-center justify-center rounded-md text-ink-3 transition-colors hover:bg-hover hover:text-ink"
                  aria-label="复制用户标识"
                  title="复制用户标识"
                  onclick={() => void copyText(card.portrait, '已复制用户标识')}
                >
                  <Copy size={14} />
                </button>
              {/if}
            </div>
          {/if}
        </dl>
      </div>
    </div>
  </div>
{/if}
