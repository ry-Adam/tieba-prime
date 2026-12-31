import { api, errorText } from '$lib/api';
import { desktop, type DesktopEvent } from '$lib/desktop-bridge';
import { mobile, openExternal } from '$lib/mobile-bridge';
import { connection } from '$lib/stores/connection.svelte';
import { ui } from '$lib/stores/ui.svelte';
import {
  detectClientPlatform,
  formatReleaseUrl,
  isActiveUpdateAvailable,
  type UpdateCheckResult,
  type UpdatePreferences,
} from '$lib/utils/update';
import { version as webVersion } from '../../../package.json';

export type UpdateProgressState = Extract<DesktopEvent, { type: 'update-progress' }>;

class UpdateStore {
  checking = $state(false);
  downloading = $state(false);
  result = $state<UpdateCheckResult | null>(null);
  prefs = $state<UpdatePreferences>({
    auto_check: true,
    skipped_version: null,
    mirror_prefix: null,
  });
  prefsLoaded = $state(false);
  progress = $state<UpdateProgressState | null>(null);

  #autoCheckScheduled = false;
  #autoCheckTimer: ReturnType<typeof setTimeout> | null = null;
  #unsubscribeEvent: (() => void) | null = null;

  readonly hasActiveUpdate = $derived(isActiveUpdateAvailable(this.result, this.prefs));
  readonly currentVersion = $derived.by(() => {
    const version = this.result?.current_version || connection.health?.version || webVersion;
    return version.startsWith('v') ? version : `v${version}`;
  });

  private getPlatform() {
    return detectClientPlatform({
      isMobileApp: mobile.available,
      isDesktop: desktop.available,
      userAgent: typeof navigator !== 'undefined' ? navigator.userAgent : '',
      platform: typeof navigator !== 'undefined' ? navigator.platform : '',
    });
  }

  private bindDesktopEvents() {
    if (this.#unsubscribeEvent || !desktop.available) return;
    this.#unsubscribeEvent = desktop.onEvent((event) => {
      if (event.type !== 'update-progress') return;
      this.progress = event;
      if (event.phase === 'done' || event.phase === 'error') {
        this.downloading = false;
      }
    });
  }

  dispose(): void {
    if (this.#autoCheckTimer) {
      clearTimeout(this.#autoCheckTimer);
      this.#autoCheckTimer = null;
    }
    this.#autoCheckScheduled = false;
    if (this.#unsubscribeEvent) {
      this.#unsubscribeEvent();
      this.#unsubscribeEvent = null;
    }
  }

  async loadPrefs(): Promise<UpdatePreferences> {
    try {
      const loaded = await api.getUpdatePrefs();
      this.prefs = loaded;
      this.prefsLoaded = true;
      return loaded;
    } catch {
      return this.prefs;
    }
  }

  initAutoUpdateCheck(): void {
    this.bindDesktopEvents();
    if (this.#autoCheckScheduled) return;
    this.#autoCheckScheduled = true;
    this.#autoCheckTimer = setTimeout(() => {
      this.#autoCheckTimer = null;
      void (async () => {
        const loaded = await this.loadPrefs();
        if (!loaded.auto_check) return;
        try {
          const res = await api.checkUpdate({
            force: false,
            platform: this.getPlatform(),
          });
          this.result = res;
        } catch {
          // 启动自动检查失败时静默吞掉，绝不打断用户
        }
      })();
    }, 5000);
  }

  async manualCheck(): Promise<UpdateCheckResult | null> {
    if (this.checking) return this.result;
    this.checking = true;
    try {
      if (!this.prefsLoaded) await this.loadPrefs();
      const res = await api.checkUpdate({
        force: true,
        platform: this.getPlatform(),
      });
      this.result = res;
      if (res.status === 'update_available' && res.latest_version) {
        ui.toast(`发现新版本 ${res.latest_version}`, 'success');
      } else if (res.status === 'up_to_date') {
        ui.toast('当前已是最新版本', 'success');
      } else if (res.status === 'no_release') {
        ui.toast('暂未发布正式版本', 'info');
      } else if (res.status === 'error') {
        ui.toast(res.error || '检查更新失败，请稍后重试', 'danger');
      }
      return res;
    } catch (e) {
      const message = e instanceof Error && e.message ? e.message : '检查更新失败，请稍后重试';
      ui.toast(message, 'danger');
      return null;
    } finally {
      this.checking = false;
    }
  }

  async updatePrefs(patch: Partial<UpdatePreferences>): Promise<boolean> {
    const next: UpdatePreferences = {
      ...this.prefs,
      ...patch,
    };
    try {
      const saved = await api.saveUpdatePrefs(next);
      this.prefs = saved;
      this.prefsLoaded = true;
      return true;
    } catch (e) {
      ui.toast(errorText(e) || '保存更新设置失败，请重试', 'danger');
      return false;
    }
  }

  async skipCurrentUpdate(): Promise<void> {
    const version = this.result?.latest_version;
    if (!version) return;
    const ok = await this.updatePrefs({ skipped_version: version });
    if (ok) ui.toast(`已忽略版本 ${version}`, 'info');
  }

  async openReleasePage(): Promise<void> {
    const url = formatReleaseUrl(this.result?.release_url);
    if (desktop.available) {
      await desktop.openUpdateRelease(url);
      return;
    }
    openExternal(url, () => ui.toast('无法打开发布页，请稍后重试', 'danger'));
  }

  async triggerDownload(): Promise<void> {
    const current = this.result;
    if (!current) return;
    const asset = current.recommended_asset;
    if (desktop.available && asset) {
      this.bindDesktopEvents();
      this.downloading = true;
      this.progress = {
        type: 'update-progress',
        phase: 'downloading',
        downloaded: 0,
        total: asset.size,
        percent: 0,
        message: '正在准备下载…',
      };
      try {
        const res = await desktop.downloadAndInstallUpdate({
          downloadUrl: asset.download_url,
          fileName: asset.name,
          checksumsUrl: current.checksums_url,
          expectedAssetName: asset.name,
        });
        if (!res.ok) {
          this.downloading = false;
          this.progress = {
            type: 'update-progress',
            phase: 'error',
            downloaded: 0,
            total: asset.size,
            percent: 0,
            message: res.error || '下载或校验失败',
          };
          ui.toast(res.error || '下载更新失败，请稍后重试', 'danger');
        } else if (res.launched) {
          this.downloading = false;
          ui.toast('安装包已启动，请按提示完成更新', 'success');
        }
      } catch {
        this.downloading = false;
        ui.toast('下载更新失败，请稍后重试', 'danger');
      }
      return;
    }

    const url = asset?.download_url
      ? formatReleaseUrl(asset.download_url)
      : formatReleaseUrl(current.release_url);
    if (mobile.available) {
      openExternal(url, () => ui.toast('无法启动下载，请稍后重试', 'danger'));
      return;
    }
    if (desktop.available) {
      await desktop.openUpdateRelease(url);
      return;
    }
    openExternal(url, () => ui.toast('无法打开下载链接，请稍后重试', 'danger'));
  }
}

export const updateStore = new UpdateStore();

if (import.meta.hot) {
  import.meta.hot.dispose(() => {
    updateStore.dispose();
  });
}
