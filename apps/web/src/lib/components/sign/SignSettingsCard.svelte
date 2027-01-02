<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import { api, errorText } from '$lib/api';
  import { getBeijingDateKey } from '$lib/utils/beijing-date';
  import { uniqueKey } from '$lib/utils/dedupe';
  import InfoTip from '$lib/components/ui/InfoTip.svelte';
  import Switch from '$lib/components/ui/Switch.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import type { SignConfig, SignLogEntry } from '$lib/types';
  import { displayName, forumTitle } from '$lib/utils/format';

  let selectedId = $state<string>('');
  let config = $state<SignConfig | null>(null);
  let logs = $state<SignLogEntry[]>([]);
  let saving = $state(false);
  let loading = $state(false);
  let timeText = $state('08:15');

  const accounts = $derived(data.accounts.value);

  $effect(() => {
    if (!selectedId && accounts.length > 0) {
      selectedId = accounts.find((a) => a.is_default)?.id ?? accounts[0].id;
    } else if (selectedId && !accounts.some((a) => a.id === selectedId)) {
      selectedId = accounts[0]?.id ?? '';
    }
  });

  async function loadAccountConfig(id: string) {
    if (!id) {
      config = null;
      logs = [];
      return;
    }
    loading = true;
    try {
      const [cfg, recent] = await Promise.all([
        api.sign.getConfig(id),
        api.sign.logs({ account_id: id, limit: 8 }),
      ]);
      config = cfg;
      logs = recent;
      timeText = `${String(cfg.daily_hour_cst).padStart(2, '0')}:${String(cfg.daily_minute_cst).padStart(2, '0')}`;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    if (selectedId) void loadAccountConfig(selectedId);
  });

  async function save(patch: Partial<{
    auto_sign_enabled: boolean;
    daily_hour_cst: number;
    daily_minute_cst: number;
    retry_on_failure: boolean;
    notify_daily_summary: boolean;
    notify_on_failure: boolean;
  }>) {
    if (!config || saving) return;
    saving = true;
    try {
      const next = await api.sign.updateConfig(config.account_id, {
        auto_sign_enabled: patch.auto_sign_enabled ?? null,
        daily_hour_cst: patch.daily_hour_cst ?? null,
        daily_minute_cst: patch.daily_minute_cst ?? null,
        retry_on_failure: patch.retry_on_failure ?? null,
        max_retries: null,
        jitter_secs: null,
        excluded_fids: null,
        notify_daily_summary: patch.notify_daily_summary ?? null,
        notify_on_failure: patch.notify_on_failure ?? null,
      });
      config = next;
      ui.toast('自动签到设置已保存', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      saving = false;
    }
  }

  function applyTime() {
    const [hRaw, mRaw] = timeText.split(':');
    const hParsed = hRaw !== undefined && hRaw.trim() !== '' ? Number(hRaw) : NaN;
    const mParsed = mRaw !== undefined && mRaw.trim() !== '' ? Number(mRaw) : NaN;
    const hour = Number.isFinite(hParsed) ? Math.max(0, Math.min(23, Math.trunc(hParsed))) : 8;
    const minute = Number.isFinite(mParsed) ? Math.max(0, Math.min(59, Math.trunc(mParsed))) : 15;
    void save({ daily_hour_cst: hour, daily_minute_cst: minute });
  }
</script>

{#if accounts.length}
  <div class="card mt-4 p-4">
    <div class="mb-3 flex flex-wrap items-center justify-between gap-2">
      <div class="flex items-center gap-1.5">
        <h4 class="font-medium text-ink">定时自动签到</h4>
        <InfoTip variant="warn" text="按北京时间每天自动签到，遇到验证或登录失效会自动暂停保护账号" label="自动签到注意事项" />
      </div>
      {#if accounts.length > 1}
        <Select
          class="h-8 w-auto min-w-32 text-xs"
          bind:value={selectedId}
          ariaLabel="选择账号"
          title="选择签到账号"
          options={accounts.map((acc) => ({ value: acc.id, label: acc.label || displayName(acc) }))}
        />
      {/if}
    </div>

    {#if loading || !config}
      <p class="py-3 text-xs text-ink-3">正在读取设置…</p>
    {:else}
      <div class="flex flex-col gap-3">
        <div class="flex items-center justify-between gap-4">
          <div class="text-sm text-ink">开启每日自动签到</div>
          <Switch
            checked={config.auto_sign_enabled}
            label="开启每日自动签到"
            disabled={saving}
            onchange={(v) => void save({ auto_sign_enabled: v })}
          />
        </div>

        <div class="flex items-center justify-between gap-4">
          <label for="sign-time-cst" class="text-sm text-ink">签到时间（北京时间）</label>
          <div class="flex items-center gap-2">
            <input
              id="sign-time-cst"
              type="time"
              class="field h-8 w-28 text-xs tabular-nums"
              bind:value={timeText}
            />
            <button type="button" class="btn h-8 px-2.5 text-xs" disabled={saving} onclick={applyTime}>
              保存
            </button>
          </div>
        </div>

        <div class="flex items-center justify-between gap-4">
          <div class="text-sm text-ink">失败自动补签</div>
          <Switch
            checked={config.retry_on_failure}
            label="失败自动补签"
            disabled={saving}
            onchange={(v) => void save({ retry_on_failure: v })}
          />
        </div>

        <div class="flex items-center justify-between gap-4">
          <div class="text-sm text-ink">签到日报通知</div>
          <Switch
            checked={config.notify_daily_summary}
            label="签到日报通知"
            disabled={saving}
            onchange={(v) => void save({ notify_daily_summary: v })}
          />
        </div>

        {#if logs.length}
          <div class="mt-1 border-t border-line pt-3">
            <p class="mb-1.5 text-xs font-medium text-ink-3">最近签到记录</p>
            <ul class="flex flex-col gap-1 text-xs text-ink-2">
              {#each logs.slice(0, 5) as row, __i (uniqueKey(`${row.fid}:${row.sign_date_cst}`, __i))}
                <li class="flex items-center justify-between gap-2">
                  <span class="truncate">{forumTitle(row.fname)}</span>
                  <span class="shrink-0 tabular-nums text-ink-3">
                    {row.status === 'success'
                      ? '已签'
                      : row.status === 'already_signed'
                        ? row.sign_date_cst === getBeijingDateKey()
                          ? '今日已签'
                          : '当日已签'
                        : row.status === 'failed'
                          ? '失败'
                          : '已跳过'}
                    · {row.sign_date_cst}
                  </span>
                </li>
              {/each}
            </ul>
          </div>
        {/if}
      </div>
    {/if}
  </div>
{/if}
