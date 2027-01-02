import Award from 'lucide-svelte/icons/award';
import Ban from 'lucide-svelte/icons/ban';
import Clock from 'lucide-svelte/icons/clock';
import Copy from 'lucide-svelte/icons/copy';
import EyeOff from 'lucide-svelte/icons/eye-off';
import Globe from 'lucide-svelte/icons/globe';
import Link from 'lucide-svelte/icons/link';
import MessageSquare from 'lucide-svelte/icons/message-square';
import PanelRight from 'lucide-svelte/icons/panel-right';
import Pin from 'lucide-svelte/icons/pin';
import Sparkles from 'lucide-svelte/icons/sparkles';
import Trash2 from 'lucide-svelte/icons/trash-2';
import UsersRound from 'lucide-svelte/icons/users-round';
import { copyText, openWebUrl, webUrl } from '$lib/actions';
import { api, errorText } from '$lib/api';
import { data } from '$lib/stores/data.svelte';
import { swrCache } from '$lib/stores/swr-cache';
import { ui, type MenuItem } from '$lib/stores/ui.svelte';
import { workspace } from '$lib/stores/workspace.svelte';
import type { AuthorBrief, CommentItem, PostItem, ThreadDetail, ThreadSummary } from '$lib/types';
import { displayName } from '$lib/utils/format';
import { buildPostMenuSpec, formatMenuPreviewHeader } from './content-menu-model';

export interface PostMenuOptions {
  onReply?: () => void;
  isThreadAuthor?: boolean;
}

export function contentMenuHeader(item: PostItem | CommentItem | ThreadSummary): string {
  const text = 'title' in item ? item.title || item.snippet || '' : item.content || '';
  return formatMenuPreviewHeader(displayName(item.author), text);
}

function isSelfAuthor(author: Pick<AuthorBrief, 'portrait' | 'user_id'>): boolean {
  const accounts = data.accounts.value;
  if (!accounts.length) return false;
  return accounts.some(
    (a) =>
      (Boolean(a.portrait) && Boolean(author.portrait) && a.portrait === author.portrait) ||
      (a.user_id > 0 && author.user_id > 0 && a.user_id === author.user_id),
  );
}

async function undoQuickMute(presetId: string, value: string) {
  try {
    const presets = await api.presets();
    const preset = presets.find((p) => p.id === presetId);
    if (!preset) return;
    const qc = preset.quick_condition;
    await api.savePreset({
      ...preset,
      quick_condition: { ...qc, user_tags: qc.user_tags.filter((v) => v !== value) },
    });
    ui.toast('已撤销屏蔽', 'success');
  } catch (e) {
    ui.toast(errorText(e), 'danger');
  }
}

async function muteAuthor(fid: number, author: AuthorBrief, onDone: () => void) {
  const name = displayName(author);
  try {
    const res = await api.quickMute({
      kind: 'user',
      value: author.portrait || name,
      label: name,
      fid,
    });
    onDone();
    ui.toast(
      `已屏蔽「${name}」`,
      'info',
      res.added ? { label: '撤销', run: () => void undoQuickMute(res.rule_preset_id, res.value) } : undefined,
    );
  } catch (e) {
    ui.toast(errorText(e), 'danger');
  }
}

function adminFlagItems(
  thread: ThreadSummary,
  onFlagChange?: (patch: Partial<Pick<ThreadSummary, 'is_good' | 'is_top'>>) => void,
): MenuItem[] {
  if (data.forum(thread.fid)?.bawu_role !== 'admin') return [];
  return [
    {
      label: thread.is_good ? '取消加精' : '设为精品',
      icon: Award,
      separated: true,
      run: async () => {
        const cancel = Boolean(thread.is_good);
        try {
          await api.setThreadGood(thread.fid, thread.tid, cancel);
          swrCache.patchThreadSummary(thread.fid, thread.tid, { is_good: !cancel });
          onFlagChange?.({ is_good: !cancel });
          ui.toast(cancel ? '已取消精品' : '已设为精品', 'success');
        } catch (e) {
          ui.toast(errorText(e), 'danger');
        }
      },
    },
    {
      label: thread.is_top ? '取消置顶' : '置顶',
      icon: Pin,
      run: async () => {
        const cancel = Boolean(thread.is_top);
        try {
          await api.setThreadTop(thread.fid, thread.tid, cancel);
          swrCache.patchThreadSummary(thread.fid, thread.tid, { is_top: !cancel });
          onFlagChange?.({ is_top: !cancel });
          ui.toast(cancel ? '已取消置顶' : '已置顶', 'success');
        } catch (e) {
          ui.toast(errorText(e), 'danger');
        }
      },
    },
  ];
}

export function isOwnThread(thread: ThreadSummary): boolean {
  return isSelfAuthor(thread.author);
}

export function canManageThreadBump(thread: ThreadSummary): boolean {
  return isOwnThread(thread) || data.canManage(thread.fid);
}

export function threadMenu(
  thread: ThreadSummary,
  onDone: () => void,
  detail?: ThreadDetail | null,
  onFlagChange?: (patch: Partial<Pick<ThreadSummary, 'is_good' | 'is_top'>>) => void,
): MenuItem[] {
  const canManage = data.canManage(thread.fid);
  const isSelf = isOwnThread(thread);
  const openDelete = () => {
    ui.deleting = {
      fid: thread.fid,
      tid: thread.tid,
      title: thread.title,
      pid: null,
      portrait: thread.author.portrait,
      authorName: displayName(thread.author),
      isThreadAuthor: true,
      withBlock: false,
      cascade: false,
      onDone,
    };
  };

  const modItems: MenuItem[] = [];
  if (detail && canManage) {
    modItems.push({
      label: '清理水贴',
      hint: '批量封禁或删回复',
      icon: UsersRound,
      separated: true,
      run: () => void (ui.sweeping = detail),
    });
  }
  if (canManageThreadBump(thread)) {
    modItems.push({
      label: '设为定时维护…',
      icon: Clock,
      separated: modItems.length === 0,
      run: () =>
        (ui.bumpTarget = {
          fid: thread.fid,
          fname: thread.fname,
          tid: thread.tid,
          thread_title: thread.title || `帖子 #${thread.tid}`,
        }),
    });
  }
  const flagItems = adminFlagItems(thread, onFlagChange);
  if (flagItems.length) {
    modItems.push(
      ...flagItems.map((item, idx) =>
        idx === 0 ? { ...item, separated: modItems.length === 0 } : item,
      ),
    );
  }
  if (canManage) {
    if (!isSelf) {
      modItems.push({
        label: '管理',
        icon: Ban,
        separated: modItems.length === 0,
        run: () => {
          data.seedUser({
            portrait: thread.author.portrait,
            nick_name: thread.author.nick_name,
            user_name: thread.author.user_name,
            avatar_url: thread.author.avatar_url,
            ip_location: thread.author.ip_location,
            level: thread.author.level,
            is_bawu: thread.author.is_bawu,
          });
          ui.openProfile(thread.author.portrait, true);
        },
      });
    }
    modItems.push({
      label: '删除主题贴',
      icon: Trash2,
      danger: true,
      separated: modItems.length === 0,
      run: openDelete,
    });
  }

  return [
    ...(!detail
      ? [
          {
            label: '在另一侧打开',
            icon: PanelRight,
            disabled: ui.mobile,
            run: () => workspace.openBeside({ tid: thread.tid, fid: thread.fid, title: thread.title }),
          },
        ]
      : []),
    {
      label: '复制帖子链接',
      icon: Link,
      run: () => void copyText(webUrl.thread(thread.tid), '链接已复制'),
    },
    {
      label: '在贴吧网页版打开',
      icon: Globe,
      run: () => openWebUrl(webUrl.thread(thread.tid), undefined, thread.title),
    },
    {
      label: '让 AI 分析',
      icon: Sparkles,
      run: () =>
        ui.askAssistant('请分析这条帖子是否存在违规、引战、广告或水贴风险，并给出简洁判断。', {
          kind: 'thread',
          fid: thread.fid,
          fname: thread.fname,
          tid: thread.tid,
          title: thread.title,
          content: thread.snippet,
          author: displayName(thread.author),
          portrait: thread.author.portrait,
          level: thread.author.level,
          ip: thread.author.ip_location,
        }),
    },
    ...(!isSelf
      ? [
          {
            label: '屏蔽此人',
            icon: EyeOff,
            run: () => void muteAuthor(thread.fid, thread.author, onDone),
          },
        ]
      : []),
    ...modItems,
  ];
}

export function postMenu(
  thread: ThreadSummary,
  item: PostItem | CommentItem,
  onDone: () => void,
  opts: PostMenuOptions = {},
): MenuItem[] {
  const isComment = 'cid' in item;
  const pid = isComment ? item.cid : item.pid;
  const isThreadAuthor =
    opts.isThreadAuthor ??
    ('is_thread_author' in item
      ? item.is_thread_author
      : Boolean(thread.author.portrait) && item.author.portrait === thread.author.portrait);
  const canManage = data.canManage(thread.fid);
  const isSelf = isSelfAuthor(item.author);

  const spec = buildPostMenuSpec({
    isComment,
    hasReply: Boolean(opts.onReply),
    isSelf,
    canManage,
  });

  const openDelete = () => {
    ui.deleting = {
      fid: thread.fid,
      tid: thread.tid,
      title: thread.title,
      pid,
      portrait: item.author.portrait,
      authorName: displayName(item.author),
      isThreadAuthor,
      withBlock: false,
      cascade: false,
      onDone,
    };
  };

  return spec.map((entry): MenuItem => {
    switch (entry.id) {
      case 'reply':
        return {
          label: entry.label,
          icon: MessageSquare,
          separated: entry.separated,
          run: () => opts.onReply?.(),
        };
      case 'copy_content':
        return {
          label: entry.label,
          icon: Copy,
          separated: entry.separated,
          run: () => {
            const text = item.content.trim();
            if (text) void copyText(text, '内容已复制');
            else void copyText(webUrl.thread(thread.tid, pid), '内容为空，已复制链接');
          },
        };
      case 'ai_analyze':
        return {
          label: entry.label,
          icon: Sparkles,
          separated: entry.separated,
          run: () =>
            ui.askAssistant(
              `请分析这条${isComment ? '楼中楼回复' : '楼层发言'}是否存在违规、引战、广告或人身攻击风险，并给出简洁判断。`,
              {
                kind: isComment ? 'comment' : 'post',
                fid: thread.fid,
                fname: thread.fname,
                tid: thread.tid,
                pid,
                title: thread.title,
                content: item.content,
                author: displayName(item.author),
                portrait: item.author.portrait,
                level: item.author.level,
                ip: item.author.ip_location,
              },
            ),
        };
      case 'mute_user':
        return {
          label: entry.label,
          icon: EyeOff,
          separated: entry.separated,
          run: () => void muteAuthor(thread.fid, item.author, onDone),
        };
      case 'manage':
        return {
          label: entry.label,
          icon: Ban,
          separated: entry.separated,
          run: () => {
            data.seedUser({
              portrait: item.author.portrait,
              nick_name: item.author.nick_name,
              user_name: item.author.user_name,
              avatar_url: item.author.avatar_url,
              ip_location: item.author.ip_location,
              level: item.author.level,
              is_bawu: item.author.is_bawu,
            });
            ui.openProfile(item.author.portrait, true);
          },
        };
      case 'delete':
        return {
          label: entry.label,
          icon: Trash2,
          danger: true,
          separated: entry.separated,
          run: openDelete,
        };
    }
  });
}
