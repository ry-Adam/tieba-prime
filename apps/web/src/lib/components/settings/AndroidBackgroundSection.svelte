<script lang="ts">
  import { errorText } from '$lib/api';
  import { mobile, type BackgroundPatrolStatus } from '$lib/mobile-bridge';
  import { ui } from '$lib/stores/ui.svelte';
  import Badge from '../ui/Badge.svelte';
  import Switch from '../ui/Switch.svelte';

  let {
    patrols = 0,
    loops = 0,
  }: {
    patrols?: number;
    loops?: number;
  } = $props();

  let status = $state<BackgroundPatrolStatus | null>(null);
  let loading = $state(true);
  let busy = $state(false);
  let lastSummary = '';
  let refreshTimers: ReturnType<typeof setTimeout>[] = [];

  const summary = $derived.by(() => {
    const parts: string[] = [];
    if (patrols > 0) parts.push(`巡检 ${patrols} 个贴吧`);
    if (loops > 0) parts.push(`循封 ${loops} 人`);
    return parts.length > 0 ? parts.join(' · ') : '暂无启用自动巡检的贴吧';
  });

  function clearRefreshTimers(): void {
    for (const timer of refreshTimers) clearTimeout(timer);
    refreshTimers = [];
  }

  function scheduleRefresh(delays: number[]): void {
    clearRefreshTimers();
    for (const delay of delays) {
      refreshTimers.push(setTimeout(() => void loadStatus(), delay));
    }
  }

  async function loadStatus(): Promise<void> {
    try {
      const next = await mobile.getBackgroundPatrolStatus();
      status = next;
      if (next.supported && summary !== lastSummary) {
        lastSummary = summary;
        void mobile.setBackgroundPatrolSummary(summary).catch(() => undefined);
      }
    } catch {
      // 旧壳或异常环境静默降级，不阻塞设置页
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    void loadStatus();
    const onVisible = () => {
      if (document.visibilityState === 'visible') void loadStatus();
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      clearRefreshTimers();
      document.removeEventListener('visibilitychange', onVisible);
    };
  });

  $effect(() => {
    const nextSummary = summary;
    if (!status?.supported || nextSummary === lastSummary) return;
    lastSummary = nextSummary;
    void mobile.setBackgroundPatrolSummary(nextSummary).catch(() => undefined);
  });

  async function togglePatrol(enabled: boolean): Promise<void> {
    if (busy || !status) return;
    busy = true;
    try {
      const next = await mobile.setBackgroundPatrolEnabled(enabled);
      status = next;
      if (enabled && next.supported) {
        lastSummary = summary;
        void mobile.setBackgroundPatrolSummary(summary).catch(() => undefined);
      }
      if (enabled) {
        ui.toast(
          next.notificationGranted
            ? '已开启常驻保活服务与系统看门狗'
            : '请先在系统弹窗中允许通知权限',
          next.notificationGranted ? 'success' : 'info',
        );
        if (!next.serviceRunning) scheduleRefresh([300, 900, 1800]);
      } else {
        ui.toast('已关闭后台巡检保活并移除常驻消息窗', 'info');
      }
    } catch (error) {
      ui.toast(errorText(error) || '切换后台保活失败，请重试', 'danger');
    } finally {
      busy = false;
    }
  }

  async function toggleAutoStart(enabled: boolean): Promise<void> {
    if (busy || !status) return;
    busy = true;
    try {
      const next = await mobile.setBackgroundAutoStart(enabled);
      status = next;
      ui.toast(
        enabled ? '已开启开机自动拉起后台巡检' : '已关闭开机自动启动',
        enabled ? 'success' : 'info',
      );
    } catch (error) {
      ui.toast(errorText(error) || '更新自启动偏好失败，请重试', 'danger');
    } finally {
      busy = false;
    }
  }

  async function runAction(action: () => Promise<void>, fallback: string): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      await action();
      scheduleRefresh([500, 1400]);
    } catch (error) {
      ui.toast(errorText(error) || fallback, 'danger');
    } finally {
      busy = false;
    }
  }

  async function openAutoStart(): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      const res = await mobile.openAutoStartSettings();
      if (res.target === 'oem_autostart') {
        ui.toast('已跳转至系统自启动管理，请允许贴吧 Prime 自启动', 'info');
      } else {
        ui.toast('未找到当前机型专属自启动页，已打开应用详情页供手动放行', 'info');
      }
      scheduleRefresh([600, 1500]);
    } catch (error) {
      ui.toast(errorText(error) || '无法打开自启动管理页', 'danger');
    } finally {
      busy = false;
    }
  }
</script>

{#if loading && !status}
  <div class="rounded-lg border border-line/70 bg-sunken/40 p-4">
    <p class="text-xs text-ink-3">正在检测 Android 后台保活与通知状态…</p>
  </div>
{:else if status?.supported}
  <div class="rounded-lg border border-line/70 bg-sunken/40 p-4 space-y-3.5">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <div class="flex flex-wrap items-center gap-2">
        <span class="text-sm font-medium text-ink">后台保活与开机自启动</span>
        <Badge tone={status.serviceRunning ? 'success' : status.enabled ? 'warning' : 'neutral'}>
          {status.serviceRunning ? '运行中' : status.enabled ? '待拉起' : '已关闭'}
        </Badge>
        <Badge tone={status.notificationGranted ? 'success' : 'warning'}>
          {status.notificationGranted ? '通知已授权' : '通知未授权'}
        </Badge>
        <Badge tone={status.ignoringBatteryOptimizations ? 'success' : 'warning'}>
          {status.ignoringBatteryOptimizations ? '省电白名单' : '受省电限制'}
        </Badge>
      </div>
      <span class="text-[11px] text-ink-3">{summary}</span>
    </div>

    <p class="rounded-md bg-panel/70 px-3 py-2 text-xs leading-relaxed text-ink-2">
      {status.statusText}
    </p>

    <div class="space-y-3 border-t border-line/60 pt-3">
      <div>
        <Switch
          checked={status.enabled}
          disabled={busy}
          onchange={(v) => void togglePatrol(v)}
          label="常驻后台保活（防误划消息窗）"
        />
        <p class="mt-1 text-[11px] leading-relaxed text-ink-3">
          划掉应用后保留静音常驻服务，误划通知会自动挂回，并由持久化系统任务与心跳闹钟双保险拉活；息屏时自动停刷通知以省电。
        </p>
      </div>
      <div>
        <Switch
          checked={status.autoStartOnBoot}
          disabled={busy}
          onchange={(v) => void toggleAutoStart(v)}
          label="开机自动启动巡检"
        />
        <p class="mt-1 text-[11px] leading-relaxed text-ink-3">
          设备重启或覆盖安装后自动恢复后台巡检与本地核心，需同时允许系统自启动。
        </p>
      </div>
    </div>

    {#if !status.notificationGranted}
      <div class="rounded-md border border-warn/35 bg-warn-soft px-3 py-2 text-[11px] text-ink-2">
        当前未授予通知权限，系统无法展示常驻消息窗。请点击下方「通知设置」开启通知后再启用保活。
      </div>
    {/if}

    <div class="flex flex-wrap gap-2 border-t border-line/60 pt-3">
      <button
        type="button"
        class="btn btn-primary h-8 px-3 text-xs"
        disabled={busy}
        onclick={() => void openAutoStart()}
      >
        前往系统自启动管理
      </button>
      {#if !status.ignoringBatteryOptimizations}
        <button
          type="button"
          class="btn h-8 px-3 text-xs"
          disabled={busy}
          onclick={() =>
            void runAction(
              () => mobile.requestBatteryOptimizationExemption(),
              '无法打开电池优化放行弹窗',
            )}
        >
          放行省电限制
        </button>
      {/if}
      <button
        type="button"
        class="btn h-8 px-3 text-xs"
        disabled={busy}
        onclick={() =>
          void runAction(() => mobile.openAppNotificationSettings(), '无法打开系统通知设置')}
      >
        通知设置
      </button>
      <button
        type="button"
        class="btn h-8 px-3 text-xs"
        disabled={busy}
        onclick={() =>
          void runAction(() => mobile.openAppDetailsSettings(), '无法打开应用详情页')}
      >
        应用详情
      </button>
    </div>

    <p class="text-[11px] leading-relaxed text-ink-3">
      快捷磁贴：下拉系统状态栏并编辑快捷开关，添加「贴吧后台巡检」磁贴后即可一键启停保活。
    </p>
  </div>
{:else if status}
  <div class="rounded-lg border border-line/70 bg-sunken/40 p-4">
    <p class="text-xs text-ink-3">当前设备不支持原生 Android 后台保活与开机自启动。</p>
  </div>
{:else}
  <div class="rounded-lg border border-line/70 bg-sunken/40 p-4">
    <p class="text-xs text-ink-3">暂无法读取 Android 后台保活状态，请升级至最新安装包后重试。</p>
  </div>
{/if}
