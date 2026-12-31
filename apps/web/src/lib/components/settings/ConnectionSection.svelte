<script lang="ts">
  import { desktop, type DesktopPreferences } from '$lib/desktop-bridge';
  import { isMobileShell, mobile } from '$lib/mobile-bridge';
  import { connection } from '$lib/stores/connection.svelte';
  import { data } from '$lib/stores/data.svelte';
  import { readingPrefs, UI_SCALES } from '$lib/stores/prefs.svelte';
  import { ui } from '$lib/stores/ui.svelte';
  import { workspace } from '$lib/stores/workspace.svelte';
  import Badge from '../ui/Badge.svelte';
  import InfoTip from '../ui/InfoTip.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import Switch from '../ui/Switch.svelte';
  import AndroidBackgroundSection from './AndroidBackgroundSection.svelte';
  import ConnectionForm from './ConnectionForm.svelte';
  import Section from './Section.svelte';

  let prefs = $state<DesktopPreferences | null>(null);
  let prefsBusy = $state(false);
  let diagBusy = $state(false);

  $effect(() => {
    void connection.refreshHealth();
    data.loops.ensure();
    if (desktop.available) {
      void desktop.getDesktopPrefs().then((loaded) => {
        if (loaded) prefs = loaded;
      });
    }
  });

  async function patchPrefs(patch: Partial<DesktopPreferences>) {
    if (prefsBusy) return;
    prefsBusy = true;
    try {
      const updated = await desktop.updateDesktopPrefs(patch);
      if (updated) {
        prefs = updated;
        ui.toast('桌面偏好已保存', 'success');
      }
    } catch {
      ui.toast('保存桌面偏好失败，请重试', 'danger');
    } finally {
      prefsBusy = false;
    }
  }

  async function exportDiag() {
    if (diagBusy) return;
    diagBusy = true;
    try {
      const res = await desktop.exportDiagnostics();
      if (res.canceled) return;
      if (res.ok) {
        ui.toast('已导出，内容不含任何账号凭据', 'success');
      } else {
        ui.toast(res.message || '导出诊断信息失败', 'danger');
      }
    } finally {
      diagBusy = false;
    }
  }

  async function openDir() {
    const res = await desktop.openInstallDir();
    if (!res.ok) ui.toast(res.error || '无法打开安装目录', 'danger');
  }

  async function openFaq() {
    const res = await desktop.openAvFaq();
    if (!res.ok) ui.toast(res.error || '无法打开排查说明', 'danger');
  }

  const health = $derived(connection.health);
  const patrols = $derived(health?.active_patrol_forums ?? data.forums.value.filter((f) => f.patrol_enabled).length);
  const loops = $derived(health?.active_loop_bans ?? data.loops.value.filter((l) => l.status === 'active').length);
</script>

<Section title="连接">
  <div class="card p-4"><ConnectionForm /></div>
  {#if health}
    <dl class="mt-4 grid grid-cols-[auto_1fr] gap-x-6 gap-y-1.5 px-1 text-sm">
      <dt class="text-ink-3">状态</dt>
      <dd class="flex items-center gap-2">{#if connection.streaming}<Badge tone="success">实时连接正常</Badge>{:else}<Badge tone="warn">实时连接断开，正在重连</Badge>{/if}{#if health.test_guard_active}<Badge tone="info">测试保护已开启</Badge>{/if}</dd>
      <dt class="text-ink-3">正在运行</dt><dd class="tabular-nums">{patrols} 个吧巡检，{loops} 个循封</dd>
      <dt class="text-ink-3">版本</dt><dd class="tabular-nums">{health.version}</dd>
    </dl>
  {/if}
  {#if connection.mode === 'cloud' && health?.auth_required}<button class="btn mt-4" onclick={() => connection.logout()}>退出登录</button>{/if}

  {#if desktop.available && prefs}
    <div class="card mt-4 divide-y divide-line">
      <div class="flex items-center justify-between gap-4 p-4">
        <h4 class="min-w-0 flex-1 font-medium">开机自动启动</h4>
        <Switch
          checked={prefs.autoStart}
          label="开机自动启动"
          disabled={prefsBusy}
          onchange={(v) => void patchPrefs({ autoStart: v })}
        />
      </div>
      <div class="flex items-center justify-between gap-4 p-4">
        <h4 class="min-w-0 flex-1 font-medium">关闭窗口时留在托盘</h4>
        <Switch
          checked={prefs.closeToTray}
          label="关闭窗口时留在托盘"
          disabled={prefsBusy}
          onchange={(v) => void patchPrefs({ closeToTray: v })}
        />
      </div>
      <div class="flex items-center justify-between gap-4 p-4">
        <h4 class="min-w-0 flex-1 font-medium">定时唤醒完成循封</h4>
        <Switch
          checked={prefs.scheduledWakeupEnabled}
          label="定时唤醒完成循封"
          disabled={prefsBusy}
          onchange={(v) => void patchPrefs({ scheduledWakeupEnabled: v })}
        />
      </div>
    </div>
  {/if}

  {#if isMobileShell()}
    <AndroidBackgroundSection {patrols} {loops} />
  {/if}
</Section>

<Section title="外观与浏览习惯">
  <Segmented
    value={ui.theme}
    label="外观"
    options={[
      { value: 'light', label: '浅色' },
      { value: 'dark', label: '深色' },
      { value: 'system', label: '跟随系统' },
    ]}
    onchange={(t) => ui.setTheme(t)}
  />
  <div class="card mt-4 divide-y divide-line">
    <div class="flex flex-wrap items-center justify-between gap-3 p-4">
      <div class="flex min-w-0 flex-1 items-center gap-1.5">
        <h4 class="font-medium">界面缩放</h4>
        <InfoTip text="可随时按 Ctrl + 加号 / 减号 / 0 快速调整" label="界面缩放快捷键" />
      </div>
      <div class="flex items-center gap-1.5">
        <button
          type="button"
          class="btn h-8 w-8 p-0 text-sm"
          aria-label="缩小界面"
          disabled={readingPrefs.uiScale <= UI_SCALES[0]}
          onclick={() => readingPrefs.stepUiScale(-1)}
        >−</button>
        <span class="min-w-[48px] text-center text-sm font-medium tabular-nums">{readingPrefs.uiScale}%</span>
        <button
          type="button"
          class="btn h-8 w-8 p-0 text-sm"
          aria-label="放大界面"
          disabled={readingPrefs.uiScale >= UI_SCALES[UI_SCALES.length - 1]}
          onclick={() => readingPrefs.stepUiScale(1)}
        >+</button>
        {#if readingPrefs.uiScale !== 100}
          <button type="button" class="btn btn-quiet h-8 px-2 text-xs text-accent-text" onclick={() => readingPrefs.resetUiScale()}>
            重置
          </button>
        {/if}
      </div>
    </div>
    <div class="flex flex-wrap items-center justify-between gap-3 p-4">
      <h4 class="min-w-0 flex-1 font-medium">看帖字号</h4>
      <Segmented
        size="sm"
        label="看帖字号"
        value={readingPrefs.fontSize}
        options={[
          { value: 'sm', label: '小' },
          { value: 'md', label: '标准' },
          { value: 'lg', label: '大' },
          { value: 'xl', label: '特大' },
        ]}
        onchange={(v) => readingPrefs.setFontSize(v)}
      />
    </div>
    <div class="flex flex-wrap items-center justify-between gap-3 p-4">
      <h4 class="min-w-0 flex-1 font-medium">看帖版宽</h4>
      <Segmented
        size="sm"
        label="看帖版宽"
        value={readingPrefs.threadWidth}
        options={[
          { value: 'narrow', label: '聚焦' },
          { value: 'standard', label: '舒展' },
          { value: 'wide', label: '宽屏' },
          { value: 'full', label: '通栏' },
        ]}
        onchange={(v) => readingPrefs.setThreadWidth(v)}
      />
    </div>
    <div class="flex flex-wrap items-center justify-between gap-3 p-4">
      <h4 class="min-w-0 flex-1 font-medium">楼层布局</h4>
      <Segmented
        size="sm"
        label="楼层布局"
        value={readingPrefs.postLayout}
        options={[
          { value: 'stream', label: '现代单栏' },
          { value: 'classic', label: '经典双栏' },
        ]}
        onchange={(v) => readingPrefs.setPostLayout(v)}
      />
    </div>
    <div class="flex flex-wrap items-center justify-between gap-3 p-4">
      <h4 class="min-w-0 flex-1 font-medium">图片大小</h4>
      <Segmented
        size="sm"
        label="图片大小"
        value={readingPrefs.imageSize}
        options={[
          { value: 'compact', label: '紧凑' },
          { value: 'medium', label: '适中' },
          { value: 'full', label: '原图' },
        ]}
        onchange={(v) => readingPrefs.setImageSize(v)}
      />
    </div>
    <div class="flex items-center justify-between gap-4 p-4">
      <h4 class="min-w-0 flex-1 font-medium">隐藏 IP 属地</h4>
      <Switch
        checked={readingPrefs.hideIpLocation}
        label="隐藏 IP 属地"
        onchange={(v) => readingPrefs.setHideIpLocation(v)}
      />
    </div>
    <div class="flex items-center justify-between gap-4 p-4">
      <h4 class="min-w-0 flex-1 font-medium">短楼中楼自动展开</h4>
      <Switch
        checked={readingPrefs.autoExpandShortComments}
        label="短楼中楼自动展开"
        onchange={(v) => readingPrefs.setAutoExpandShortComments(v)}
      />
    </div>
    <div class="flex items-center justify-between gap-4 p-4">
      <h4 class="min-w-0 flex-1 font-medium">已屏蔽用户与关键词</h4>
      <button
        type="button"
        class="btn h-8 shrink-0 text-xs"
        onclick={() => {
          ui.rulesScope = 'browse_control';
          workspace.openPage('rules');
        }}
      >
        去管理
      </button>
    </div>
    <div class="flex items-center justify-between gap-4 p-4">
      <div class="min-w-0 flex-1">
        <h4 class="font-medium">剪贴板贴吧链接提示</h4>
        <p class="mt-0.5 text-xs text-ink-3">返回应用时自动识别剪贴板里的贴吧链接并提示一键直达，不会自动跳转</p>
      </div>
      <Switch
        checked={ui.clipboardLinkSniff}
        label="剪贴板贴吧链接提示"
        onchange={(v) => ui.setClipboardLinkSniff(v)}
      />
    </div>
    {#if mobile.available}
      <div class="flex items-center justify-between gap-4 p-4">
        <div class="min-w-0 flex-1">
          <h4 class="font-medium">默认打开贴吧链接</h4>
          <p class="mt-0.5 text-xs text-ink-3">Android 12+ 请在「默认打开 → 支持的链接」中勾选贴吧域名以系统级直达</p>
        </div>
        <button
          type="button"
          class="btn h-8 shrink-0 text-xs"
          data-testid="settings-open-app-links"
          onclick={() => {
            if (!mobile.openAppLinksSettings()) {
              ui.toast('当前设备不支持打开默认链接设置', 'info');
            }
          }}
        >
          去设置
        </button>
      </div>
    {/if}
    {#if data.hasModSurface}
      <div class="flex items-center justify-between gap-4 p-4">
        <h4 class="min-w-0 flex-1 font-medium">收起吧务入口</h4>
        <Switch checked={ui.hideModTools} label="收起吧务入口" onchange={(v) => ui.setHideModTools(v)} />
      </div>
    {/if}
  </div>
</Section>

{#if desktop.available}
  <Section title="关于与排查">
    <div class="flex flex-wrap gap-2 max-md:grid max-md:grid-cols-2 max-md:gap-2">
      <button type="button" class="btn max-md:w-full max-md:justify-center" disabled={diagBusy} onclick={() => void exportDiag()}>
        {diagBusy ? '正在导出…' : '导出脱敏诊断信息'}
      </button>
      <button type="button" class="btn btn-quiet max-md:w-full max-md:justify-center" onclick={() => void openDir()}>
        打开安装目录
      </button>
      <button type="button" class="btn btn-quiet max-md:col-span-2 max-md:w-full max-md:justify-center" onclick={() => void openFaq()}>
        安全软件误报排查说明
      </button>
    </div>
  </Section>
{/if}
