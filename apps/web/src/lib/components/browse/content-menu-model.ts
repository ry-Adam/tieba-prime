export type PostMenuActionId =
  | 'reply'
  | 'copy_content'
  | 'ai_analyze'
  | 'mute_user'
  | 'manage'
  | 'delete';

export interface PostMenuDescriptor {
  id: PostMenuActionId;
  label: string;
  danger?: boolean;
  separated?: boolean;
}

export interface BuildPostMenuSpecInput {
  isComment: boolean;
  hasReply: boolean;
  isSelf: boolean;
  canManage: boolean;
}

/** 构造精简后的楼层 / 楼中楼操作菜单结构（无冗余项，便于纯单测校验） */
export function buildPostMenuSpec(input: BuildPostMenuSpecInput): PostMenuDescriptor[] {
  const items: PostMenuDescriptor[] = [];
  if (input.hasReply) {
    items.push({ id: 'reply', label: '回复' });
  }
  items.push({ id: 'copy_content', label: '复制内容' });
  items.push({ id: 'ai_analyze', label: '让 AI 分析' });
  if (!input.isSelf) {
    items.push({ id: 'mute_user', label: '屏蔽此人' });
  }
  if (input.canManage) {
    let modStarted = false;
    if (!input.isSelf) {
      items.push({ id: 'manage', label: '管理', separated: true });
      modStarted = true;
    }
    items.push({
      id: 'delete',
      label: input.isComment ? '删除回复' : '删除这一楼',
      danger: true,
      separated: !modStarted,
    });
  }
  return items;
}

/** 构造手机端底部菜单顶部的单行预览标题，如「烤～面～筋～：符合历史」 */
export function formatMenuPreviewHeader(
  authorLabel: string,
  text: string,
  maxTextLen = 40,
): string {
  const author = authorLabel.trim();
  const body = text.replace(/\s+/g, ' ').trim();
  const excerpt = body.length > maxTextLen ? `${body.slice(0, maxTextLen)}…` : body;
  if (author && excerpt) return `${author}：${excerpt}`;
  return author || excerpt;
}
