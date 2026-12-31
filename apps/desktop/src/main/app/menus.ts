import {
  Menu,
  type BrowserWindow,
  type ContextMenuParams,
  type MenuItemConstructorOptions,
} from 'electron';
import { APP_DISPLAY_NAME } from '../window-config';

export function configureApplicationMenu(): void {
  if (process.platform !== 'darwin') {
    // Hide the default File / Edit / View / Help menu bar on Windows & Linux.
    Menu.setApplicationMenu(null);
    return;
  }

  // Keep a minimal clean Chinese menu on macOS so standard Cmd shortcuts work natively.
  const template: MenuItemConstructorOptions[] = [
    {
      label: APP_DISPLAY_NAME,
      submenu: [
        { role: 'about', label: `关于 ${APP_DISPLAY_NAME}` },
        { type: 'separator' },
        { role: 'hide', label: `隐藏 ${APP_DISPLAY_NAME}` },
        { role: 'hideOthers', label: '隐藏其他' },
        { role: 'unhide', label: '显示全部' },
        { type: 'separator' },
        { role: 'quit', label: `退出 ${APP_DISPLAY_NAME}` },
      ],
    },
    {
      label: '编辑',
      submenu: [
        { role: 'undo', label: '撤销' },
        { role: 'redo', label: '重做' },
        { type: 'separator' },
        { role: 'cut', label: '剪切' },
        { role: 'copy', label: '复制' },
        { role: 'paste', label: '粘贴' },
        { role: 'selectAll', label: '全选' },
      ],
    },
    {
      label: '窗口',
      submenu: [
        { role: 'minimize', label: '最小化' },
        { role: 'zoom', label: '缩放' },
        { role: 'close', label: '关闭窗口' },
        { type: 'separator' },
        { role: 'front', label: '前置全部窗口' },
      ],
    },
  ];
  Menu.setApplicationMenu(Menu.buildFromTemplate(template));
}

export function buildMainWindowContextMenuTemplate(
  win: BrowserWindow,
  params: ContextMenuParams,
  devMode: boolean,
): MenuItemConstructorOptions[] {
  const wc = win.webContents;
  const template: MenuItemConstructorOptions[] = [];

  if (params.isEditable) {
    template.push(
      { role: 'undo', label: '撤销', enabled: params.editFlags.canUndo },
      { role: 'redo', label: '重做', enabled: params.editFlags.canRedo },
      { type: 'separator' },
      { role: 'cut', label: '剪切', enabled: params.editFlags.canCut },
      { role: 'copy', label: '复制', enabled: params.editFlags.canCopy },
      { role: 'paste', label: '粘贴', enabled: params.editFlags.canPaste },
      { role: 'selectAll', label: '全选', enabled: params.editFlags.canSelectAll },
    );
  } else if (params.selectionText.trim().length > 0) {
    template.push(
      { role: 'copy', label: '复制', enabled: params.editFlags.canCopy },
      { role: 'selectAll', label: '全选', enabled: params.editFlags.canSelectAll },
    );
  } else {
    template.push({
      label: '刷新界面',
      click: () => {
        if (!wc.isDestroyed()) {
          wc.reload();
        }
      },
    });
    if (wc.navigationHistory.canGoBack()) {
      template.push({
        label: '返回上一页',
        click: () => {
          if (!wc.isDestroyed() && wc.navigationHistory.canGoBack()) {
            wc.navigationHistory.goBack();
          }
        },
      });
    }
  }

  if (devMode) {
    template.push(
      { type: 'separator' },
      {
        label: '检查元素',
        click: () => {
          if (!wc.isDestroyed()) {
            wc.inspectElement(params.x, params.y);
          }
        },
      },
    );
  }

  return template;
}
