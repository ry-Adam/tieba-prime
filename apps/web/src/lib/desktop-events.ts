import { openLink, openNotification, saveFile, sendToRuleTest } from './actions';
import { errorText } from './api';
import { desktop, type DesktopContextPayload } from './desktop-bridge';
import { connection } from './stores/connection.svelte';
import { data } from './stores/data.svelte';
import { events } from './stores/events';
import { progress } from './stores/progress.svelte';
import { ui } from './stores/ui.svelte';
import { workspace } from './stores/workspace.svelte';

/** 长图取证：截取整页并存成图片 */
export async function captureWebTab(tabId: string): Promise<void> {
  try {
    const shot = await desktop.capture(tabId, true);
    if (!shot) return;
    const stamp = new Date().toISOString().slice(0, 19).replace(/[T:]/g, '-');
    saveFile(`取证-${stamp}.png`, shot.dataUrl);
    ui.toast('长图已保存', 'success');
  } catch (error) {
    ui.toast(errorText(error), 'danger');
  }
}

async function sendPageToRuleTest(payload: DesktopContextPayload): Promise<void> {
  const page = payload.selectionText ? null : await desktop.summary(payload.tabId).catch(() => null);
  sendToRuleTest({
    title: page?.title ?? '',
    content: payload.selectionText || page?.textExcerpt || '',
    forum: payload.parsed.fname ?? '',
  });
}

export function listenToDesktop(): () => void {
  const offWake = desktop.onWakeFromSleep(() => {
    events.connect();
    void progress.loadSignStatus();
    void connection.refreshHealth();
  });
  const offEvent = desktop.onEvent((event) => {
    switch (event.type) {
      case 'tab-updated':
        return workspace.syncWeb(event.tab);
      case 'tab-closed':
        return workspace.dropWeb(event.tabId);
      case 'modal-snapshot':
        workspace.webSnapshot = event.dataUrl;
        return;
      case 'account-synced':
        ui.toast('账号已登录并同步', 'success');
        return void data.accounts.load();
      case 'account-sync-error':
        return ui.toast(event.message, 'danger');
      case 'notification-click': {
        const link = event.deepLink;
        if (link && typeof link === 'object' && !Array.isArray(link) && link.kind === 'home') {
          return workspace.openHome();
        }
        return openNotification(link);
      }
      case 'external-url-request': {
        ui.externalUrlRequest = {
          token: event.token,
          url: event.url,
          host: event.host,
          tabId: event.tabId,
          accountKey: event.accountKey,
        };
        return;
      }
      case 'patrol-paused-changed':
        data.setPatrolPaused(event.paused);
        void connection.refreshHealth();
        void data.forums.load();
        void data.loadPatrolStatus();
        return ui.toast(event.paused ? '自动巡检已暂停' : '自动巡检已恢复');
      case 'core-status':
        // 本机服务重启后端口和令牌都会变，直接用壳给的新地址重连
        if (event.status === 'ready' && event.connection && connection.mode === 'local') {
          void connection.start(event.connection);
        } else if (event.status === 'error') {
          ui.toast(event.message ?? '本机服务出错，正在尝试恢复', 'danger');
        }
        return;
      case 'wake-from-sleep':
        events.connect();
        void progress.loadSignStatus();
        void connection.refreshHealth();
        return;
      case 'context-action': {
        const { action, payload } = event;
        if (action === 'capture_screenshot') return void captureWebTab(payload.tabId);
        if (action === 'send_to_rule_test') return void sendPageToRuleTest(payload);
        return openLink(payload.parsed);
      }
    }
  });
  return () => {
    offWake();
    offEvent();
  };
}
