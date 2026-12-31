import Bell from 'lucide-svelte/icons/bell';
import Inbox from 'lucide-svelte/icons/inbox';
import MessagesSquare from 'lucide-svelte/icons/messages-square';
import Repeat from 'lucide-svelte/icons/repeat';
import ScanSearch from 'lucide-svelte/icons/scan-search';
import Settings from 'lucide-svelte/icons/settings';
import { workspace, type PageKey } from '$lib/stores/workspace.svelte';

export const NAV = [
  { key: 'home', label: '逛贴', short: '逛贴', icon: MessagesSquare },
  { key: 'messages', label: '消息', short: '消息', icon: Bell },
  { key: 'inbox', label: '待审箱', short: '待审', icon: Inbox },
  { key: 'rules', label: '规则与巡检', short: '规则', icon: ScanSearch },
  { key: 'batch', label: '批量与循封', short: '批量', icon: Repeat },
  { key: 'settings', label: '设置', short: '设置', icon: Settings },
] as const;

export function navActive(key: string): boolean {
  const tab = workspace.active;
  if (key === 'home') return tab.kind === 'home';
  if (tab.kind === 'page') {
    if (key === 'rules' && tab.page === 'rules_advanced') return true;
    return tab.page === key;
  }
  return false;
}

/** 移动端底部导航专用：在子页面时继续保持所属根标签高亮 */
export function navActiveRoot(key: string): boolean {
  if (key === 'home' || key === 'forums' || key === 'messages' || key === 'mine') {
    const expected = key === 'home' ? 'home' : `page:${key}`;
    return workspace.activeRootId === expected;
  }
  return navActive(key);
}

/** 一级主标签切换：手机底栏切到对应一级根页并重置子页返回栈；桌面「逛贴」支持回到最近阅读 */
export function navTo(key: 'home' | PageKey, last: string): void {
  if (key === 'forums' || key === 'messages' || key === 'mine') {
    workspace.switchRootTab(key);
    return;
  }
  if (key === 'home') {
    if (workspace.activeId === 'home') return;
    // 正停在「上次阅读位置」本身（某个吧或帖子）时再点首页，应当真的回首页
    if (workspace.isMobileRoot(workspace.activeId) || workspace.activeId === last || !workspace.find(last)) {
      workspace.switchRootTab('home');
    } else {
      workspace.activate(last);
    }
    return;
  }
  workspace.openPage(key);
}
