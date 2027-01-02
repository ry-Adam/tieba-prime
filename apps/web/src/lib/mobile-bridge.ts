/**
 * 安卓壳桥接。命令与 apps/mobile/src-tauri/src/lib.rs 对齐。
 *
 * 内嵌服务每次启动都会换端口和令牌，因此连接信息只能现取，不能缓存到本机偏好里。
 * 网页登录由壳直接写入本机服务，页面只会得到脱敏后的账号，接触不到登录凭据。
 */
import type { DesktopServerConnection } from './desktop-bridge';
import type { AccountRole } from './types';

type Invoke = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

declare global {
  interface Window {
    __TAURI_INTERNALS__?: {
      invoke?: Invoke;
      /** 可选同步深链消费接口（供原生壳在首帧同步注入冷启动/分享链接） */
      consumePendingDeepLink?: () => string | null;
    };
    __TAURI__?: { core?: { invoke?: Invoke }; invoke?: Invoke };
  }
}

export interface TiebaDeepLinkEventDetail {
  url?: string;
  text?: string;
  action?: string;
}

function invoker(): Invoke | undefined {
  if (typeof window === 'undefined') return undefined;
  const { __TAURI_INTERNALS__: internals, __TAURI__: api } = window;
  if (internals?.invoke) return (command, args) => internals.invoke!(command, args);
  if (api?.core?.invoke) return (command, args) => api.core!.invoke!(command, args);
  return api?.invoke ? (command, args) => api.invoke!(command, args) : undefined;
}

async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  const invoke = invoker();
  if (!invoke) throw new Error('当前设备不支持这个操作');
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    // 壳里的失败以纯文本抛出，统一成 Error 才能带上原因
    throw error instanceof Error ? error : new Error(typeof error === 'string' && error ? error : '操作失败，请重试');
  }
}

export interface BackgroundPatrolStatus {
  supported: boolean;
  enabled: boolean;
  autoStartOnBoot: boolean;
  serviceRunning: boolean;
  notificationGranted: boolean;
  ignoringBatteryOptimizations: boolean;
  statusText: string;
}

export interface AutoStartOpenResult {
  opened: boolean;
  target: 'oem_autostart' | 'app_details';
}

export interface MobileSaveFileResult {
  ok: boolean;
  location: string;
  filename: string;
}

export interface MobileAudioRecordingResult {
  ok: boolean;
  audioBase64: string;
  mimeType: string;
  filename: string;
  durationMs: number;
}

export interface MobileSpeechResult {
  ok: boolean;
  text: string;
  cancelled?: boolean;
  error?: string;
}

interface LocalServerInfo {
  base_url: string;
  ws_url: string;
  local_token: string;
  version?: string;
  running?: boolean;
}

export const mobile = {
  get available(): boolean {
    return invoker() !== undefined;
  },

  /** 内嵌服务的实际地址；还没启动好时抛错，由连接层自动重试 */
  async connection(): Promise<DesktopServerConnection> {
    const info = await call<LocalServerInfo>('get_local_server_info');
    if (!info?.base_url || info.running === false) throw new Error('本机服务还没有准备好');
    return {
      baseUrl: info.base_url,
      wsUrl: info.ws_url,
      token: info.local_token || null,
      mode: 'desktop_local',
      version: info.version,
      managed: true,
    };
  },

  /** 打开原生网页登录，成功返回时账号已经写进本机服务。用户自己退出时返回 false。 */
  async openLogin(role: AccountRole, clearCookies = false): Promise<boolean> {
    try {
      await call('open_tieba_login', { role, clearCookies });
      return true;
    } catch (error) {
      if (error instanceof Error && error.message.includes('已取消')) return false;
      throw error;
    }
  },

  openExternal: (url: string): Promise<void> => call('open_external_url', { url }),

  notify: (title: string, body: string, deepLink: unknown, sound = true): Promise<void> =>
    call('show_native_notification', { title, body, deepLink: deepLink ?? null, sound }),

  /** 通过原生 MediaStore / 系统分享保存图片或导出文件（解决 Android WebView 不支持 blob 下载的问题） */
  saveFile: (
    filename: string,
    mimeType: string,
    dataBase64: string,
  ): Promise<MobileSaveFileResult> =>
    call<MobileSaveFileResult>('save_file', { filename, mimeType, dataBase64 }),

  /** 开始 Android 原生麦克风录音（供云端转写 API 使用） */
  startAudioRecording: (): Promise<{ ok: boolean }> => call<{ ok: boolean }>('start_audio_recording'),

  /** 停止或取消 Android 原生录音；取消时丢弃录音文件并返回空数据 */
  stopAudioRecording: (cancel = false): Promise<MobileAudioRecordingResult> =>
    call<MobileAudioRecordingResult>('stop_audio_recording', { cancel }),

  /** 调用 Android 系统原生语音识别 */
  recognizeSpeechNative: (language = 'zh-CN'): Promise<MobileSpeechResult> =>
    call<MobileSpeechResult>('recognize_speech_native', { language }),

  /** 同步安卓顶部状态栏与底部导航栏深浅色，避免应用内夜间模式出现上下白边 */
  setSystemBarsTheme(theme: 'light' | 'dark' | 'system'): Promise<void> {
    if (!this.available) return Promise.resolve();
    return call<void>('set_system_bars_theme', { theme }).catch(() => {
      // 忽略旧版壳未注册该命令时的异常
    });
  },

  /** 读取 Android 后台保活常驻服务、自启动与省电白名单状态 */
  getBackgroundPatrolStatus: (): Promise<BackgroundPatrolStatus> =>
    call<BackgroundPatrolStatus>('get_background_patrol_status'),

  /** 开启/关闭 Android 常驻通知前台保活服务（Android 13+ 会自动触发通知权限申请） */
  setBackgroundPatrolEnabled: (enabled: boolean): Promise<BackgroundPatrolStatus> =>
    call<BackgroundPatrolStatus>('set_background_patrol_enabled', { enabled }),

  /** 开启/关闭开机自启动与覆盖更新后自动拉起 */
  setBackgroundAutoStart: (enabled: boolean): Promise<BackgroundPatrolStatus> =>
    call<BackgroundPatrolStatus>('set_background_auto_start', { enabled }),

  /** 同步当前巡检与循封数量摘要到常驻通知栏 */
  setBackgroundPatrolSummary(summary: string): Promise<void> {
    if (!this.available) return Promise.resolve();
    return call<void>('set_background_patrol_summary', { summary }).catch(() => {
      // 旧版壳未注册该命令时静默忽略
    });
  },

  /** 打开系统「忽略电池优化 / 省电白名单」授权弹窗或列表 */
  requestBatteryOptimizationExemption: (): Promise<void> =>
    call<void>('request_battery_optimization_exemption'),

  /** 打开系统应用通知设置页 */
  openAppNotificationSettings: (): Promise<void> => call<void>('open_app_notification_settings'),

  /** 尝试直达主流国产 ROM 原生自启动管理页，未命中时回退至系统应用详情页 */
  openAutoStartSettings: (): Promise<AutoStartOpenResult> =>
    call<AutoStartOpenResult>('open_auto_start_settings'),

  /** 打开系统应用详情页（用于配置小米/华为/OPPO/vivo 自启动与无限制后台策略） */
  openAppDetailsSettings: (): Promise<void> => call<void>('open_app_details_settings'),

  /** 同步读取并清空原生壳注入到 window.__TAURI_INTERNALS__ 的待处理深链 */
  consumePendingDeepLink(): string | null {
    if (typeof window === 'undefined') return null;
    try {
      const getter = window.__TAURI_INTERNALS__?.consumePendingDeepLink;
      if (typeof getter !== 'function') return null;
      const raw = getter();
      return typeof raw === 'string' && raw.trim() ? raw.trim() : null;
    } catch {
      return null;
    }
  },

  /** 打开 Android 12+「默认打开 → 支持的链接」设置页（不支持时回退至应用详情页） */
  openAppLinksSettings(): boolean {
    if (!this.available) return false;
    void call<void>('open_app_links_settings').catch(() => {
      void call<void>('open_app_details_settings').catch(() => {});
    });
    return true;
  },

  /** 原子取走并清空冷启动/后台通知积累的深链队列 */
  takePendingDeepLink(): Promise<{ deepLink: string | null; pending: string[] }> {
    if (!this.available) return Promise.resolve({ deepLink: null, pending: [] });
    return call<{ deepLink?: string | null; pending?: string[] } | null>('take_pending_deep_link')
      .then((res) => ({
        deepLink: typeof res?.deepLink === 'string' ? res.deepLink : null,
        pending: Array.isArray(res?.pending) ? res.pending : [],
      }))
      .catch(() => ({ deepLink: null, pending: [] }));
  },

  /** 监听安卓热启动通过 WebView 派发的通知 / tiebaprime:// 深链事件 */
  onDeepLink(handler: (deepLink: string) => void): () => void {
    if (typeof window === 'undefined') return () => {};
    const legacyListener = (event: Event) => {
      const custom = event as CustomEvent<{ deepLink?: unknown }>;
      const raw = custom.detail?.deepLink;
      if (typeof raw === 'string' && raw.trim()) {
        event.preventDefault();
        handler(raw.trim());
      }
    };
    const universalListener = (event: Event) => {
      const custom = event as CustomEvent<TiebaDeepLinkEventDetail>;
      const raw =
        (typeof custom.detail?.url === 'string' && custom.detail.url.trim()) ||
        (typeof custom.detail?.text === 'string' && custom.detail.text.trim()) ||
        '';
      if (raw) {
        event.preventDefault();
        handler(raw);
      }
    };
    window.addEventListener('tiebaprime:deep-link', legacyListener);
    window.addEventListener('tieba-prime:deeplink', universalListener);
    return () => {
      window.removeEventListener('tiebaprime:deep-link', legacyListener);
      window.removeEventListener('tieba-prime:deeplink', universalListener);
    };
  },
};

/** 当前是否运行在 Tauri 移动端壳环境中 */
export function isMobileShell(): boolean {
  return mobile.available;
}

/** 用系统浏览器打开网址；安卓壳里的页面不能自己开新窗口 */
export function openExternal(url: string, onfail?: (error: unknown) => void): void {
  if (mobile.available) mobile.openExternal(url).catch((error: unknown) => onfail?.(error));
  else window.open(url, '_blank', 'noopener,noreferrer');
}
