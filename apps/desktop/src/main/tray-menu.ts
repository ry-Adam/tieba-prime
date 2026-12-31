import type { DesktopPreferences, TraySignSummary } from '../shared/types';

export interface TrayMenuItemState {
  checked?: boolean;
}

export interface TrayMenuItemSpec {
  id?: string;
  label?: string;
  toolTip?: string;
  type?: 'normal' | 'separator' | 'checkbox' | 'submenu';
  checked?: boolean;
  enabled?: boolean;
  submenu?: TrayMenuItemSpec[];
  click?: (menuItem: TrayMenuItemState) => void;
}

export interface TrayMenuTemplateInput {
  isMainWindowShown?: boolean;
  patrolPaused: boolean;
  patrolToggleBusy: boolean;
  signSummary?: TraySignSummary | null;
  scheduledWakeupBusy?: boolean;
  scheduledWakeupSupported?: boolean;
  scheduledWakeupHidden?: boolean;
  scheduledWakeupTooltip?: string;
  prefs: DesktopPreferences;
  onShowMainWindow: () => void;
  onHideMainWindow?: () => void;
  onNavigateRoute: (hashRoute: string) => void;
  onOpenSignSummary?: () => void;
  onTogglePatrol: () => void;
  onToggleAutoStart: (checked: boolean) => void;
  onToggleCloseToTray: (checked: boolean) => void;
  onToggleScheduledWakeup: (checked: boolean) => void;
  onOpenUserDataDir: () => void;
  onRequestQuit: () => void;
}

export function formatTraySignLabel(summary?: TraySignSummary | null): string | null {
  if (!summary || !summary.loggedIn) {
    return null;
  }
  const total = Math.max(0, Math.floor(summary.total));
  const signed = Math.max(0, Math.min(total || Math.floor(summary.signed), Math.floor(summary.signed)));
  if (total > 0 && signed >= total) {
    return '今日已全部签到';
  }
  if (total > 0) {
    return `今日签到：已签 ${signed}/${total}`;
  }
  return '今日签到：待检查';
}

export function buildTrayMenuTemplate(
  input: TrayMenuTemplateInput,
): TrayMenuItemSpec[] {
  const scheduledWakeupSupported = input.scheduledWakeupSupported !== false;
  const scheduledWakeupHidden = input.scheduledWakeupHidden === true;
  const signLabel = formatTraySignLabel(input.signSummary);

  const prefsSubmenu: TrayMenuItemSpec[] = [
    {
      id: 'pref-auto-start',
      label: '开机自动启动',
      type: 'checkbox',
      checked: input.prefs.autoStart,
      click: (menuItem: TrayMenuItemState) => {
        input.onToggleAutoStart(Boolean(menuItem.checked));
      },
    },
    {
      id: 'pref-close-to-tray',
      label: '关闭窗口时留在托盘',
      type: 'checkbox',
      checked: input.prefs.closeToTray,
      click: (menuItem: TrayMenuItemState) => {
        input.onToggleCloseToTray(Boolean(menuItem.checked));
      },
    },
    ...(scheduledWakeupHidden
      ? []
      : [
          {
            id: 'pref-scheduled-wakeup',
            label: '定时唤醒完成循封',
            type: 'checkbox' as const,
            checked: scheduledWakeupSupported && input.prefs.scheduledWakeupEnabled,
            enabled: scheduledWakeupSupported && !input.scheduledWakeupBusy,
            ...(input.scheduledWakeupTooltip
              ? {
                  toolTip: input.scheduledWakeupTooltip,
                }
              : {}),
            click: (menuItem: TrayMenuItemState) => {
              input.onToggleScheduledWakeup(Boolean(menuItem.checked));
            },
          },
        ]),
    { type: 'separator' },
    {
      id: 'nav-settings',
      label: '打开软件设置',
      click: () => input.onNavigateRoute('#/settings'),
    },
    {
      id: 'open-data-dir',
      label: '打开数据目录',
      click: () => input.onOpenUserDataDir(),
    },
  ];

  const items: TrayMenuItemSpec[] = [
    {
      id: 'open-app',
      label: '打开 贴吧 Prime',
      click: () => input.onShowMainWindow(),
    },
  ];

  if (signLabel) {
    items.push({
      id: 'sign-summary',
      label: signLabel,
      click: () => {
        if (input.onOpenSignSummary) {
          input.onOpenSignSummary();
        } else {
          input.onNavigateRoute('#/settings');
        }
      },
    });
  }

  items.push(
    { type: 'separator' },
    {
      id: 'nav-inbox',
      label: '待审处理箱',
      click: () => input.onNavigateRoute('#/inbox'),
    },
    {
      id: 'nav-batch',
      label: '循封任务',
      click: () => input.onNavigateRoute('#/batch'),
    },
    { type: 'separator' },
    {
      id: 'toggle-patrol',
      label: input.patrolPaused ? '恢复后台巡检' : '暂停后台巡检',
      enabled: !input.patrolToggleBusy,
      click: () => input.onTogglePatrol(),
    },
    {
      id: 'prefs-submenu',
      label: '偏好设置',
      type: 'submenu',
      submenu: prefsSubmenu,
    },
    { type: 'separator' },
    {
      id: 'quit',
      label: '退出 贴吧 Prime',
      click: () => input.onRequestQuit(),
    },
  );

  return items;
}
