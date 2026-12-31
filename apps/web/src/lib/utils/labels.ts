/** 枚举值 -> 界面用语。带 Record 类型，领域模型新增枚举时这里会直接报类型错误。 */
import type {
  Account,
  AccountHealth,
  AccountRole,
  AssistantPermissionDomain,
  BatchJobStatus,
  BawuRole,
  FootprintSource,
  Forum,
  LoopBanStatus,
  ModelProtocol,
  NotificationChannelType,
  NotificationEventType,
  PermissionPolicy,
  ReviewQueueItem,
  RuleScope,
  ThinkingEffort,
  ThreadBumpStatus,
} from '../types';

export type Tone = 'neutral' | 'info' | 'warn' | 'danger' | 'success';

export const BAN_DAYS = [1, 3, 10, 30, 90] as const;
export const MAX_BAN_DAYS = 90;

export const bawuRole: Record<BawuRole, string> = {
  none: '普通吧友',
  admin: '大吧主',
  manager: '小吧主',
  assistant: '吧务',
};

export const accountRole: Record<AccountRole, { label: string; hint: string }> = {
  moderator: { label: '吧务主号', hint: '逛贴与吧务处置' },
  crawler: { label: '巡检备用号', hint: '只负责看帖和巡检，保护主号' },
  reader: { label: '日常浏览号', hint: '日常浏览' },
};

export const accountHealth: Record<AccountHealth, { label: string; tone: Tone }> = {
  active: { label: '登录正常', tone: 'success' },
  expired: { label: '登录已失效', tone: 'danger' },
  rate_limited: { label: '操作受限', tone: 'warn' },
  unknown: { label: '尚未检测', tone: 'neutral' },
};

export const batchStatus: Record<BatchJobStatus, { label: string; tone: Tone }> = {
  pending: { label: '排队中', tone: 'neutral' },
  running: { label: '进行中', tone: 'info' },
  completed: { label: '全部完成', tone: 'success' },
  partial_failed: { label: '部分失败', tone: 'warn' },
  cancelled: { label: '已取消', tone: 'neutral' },
};

export const batchItemStatus: Record<string, { label: string; tone: Tone }> = {
  pending: { label: '待处理', tone: 'neutral' },
  success: { label: '已封禁', tone: 'success' },
  ok: { label: '已封禁', tone: 'success' },
  failed: { label: '失败', tone: 'danger' },
  skipped_protected: { label: '已保护，不会封禁', tone: 'warn' },
  skipped: { label: '已跳过', tone: 'neutral' },
};

export const loopStatus: Record<LoopBanStatus, { label: string; tone: Tone }> = {
  active: { label: '循封中', tone: 'success' },
  paused: { label: '已暂停', tone: 'neutral' },
  completed: { label: '已完成', tone: 'neutral' },
  error_paused: { label: '出错暂停', tone: 'danger' },
};

export const ruleScope: Record<RuleScope, { label: string }> = {
  browse_control: { label: '逛吧显示' },
  interest_radar: { label: '兴趣雷达' },
  forum_patrol: { label: '自动巡检' },
};

export const moderationAction: Record<string, string> = {
  none: '不处置',
  review: '放进待审箱',
  delete: '删除内容',
  delete_and_block: '删除并封禁',
  block_only: '仅封禁',
  add_loop_ban: '加入循环封禁',
};

export const displayModes: Record<string, string> = {
  normal: '正常显示',
  dimmed: '淡化',
  collapsed: '折叠',
  hidden: '隐藏',
  highlighted: '高亮',
};

/** 判定结果/违规类别 -> 自然中文，避免界面泄漏原始英文枚举 */
export const reviewCategory: Record<string, string> = {
  spam_ad: '疑似引流广告',
  spam_ad_obfuscation: '变体引流广告',
  ad: '疑似广告',
  boundary_review: '需人工复核',
  harassment: '人身攻击',
  abuse: '辱骂攻击',
  off_topic: '偏题灌水',
  illegal: '违规内容',
  scam: '疑似诈骗',
  phishing: '钓鱼链接',
  nsfw: '不当内容',
  water: '纯水顶帖',
  clean: '正常内容',
  normal: '正常内容',
  suspected_violation: '疑似违规',
  violation: '违规内容',
  rule_match: '规则命中',
  review: '待复核',
  queued_review: '待复核',
  dry_run_match: '试跑命中',
  dry_run_matched: '试跑命中',
  enforced: '已执行',
  skipped: '已跳过',
  error: '处理异常',
  unknown: '待复核',
  exception: '放行例外',
  whitelist_exception: '放行例外',
};

/** 吧规词库分类 -> 自然中文（兼容历史英文标识） */
export function loreCategoryText(raw?: string | null): string {
  const value = raw?.trim();
  if (!value) return '吧规';
  const key = value.toLowerCase();
  if (key === 'exception' || key === 'whitelist_exception') return '放行例外';
  return value;
}

const RAW_SNAKE_RE = /^[a-z][a-z0-9]*(?:_[a-z0-9]+)+$/;
const RAW_ASCII_WORD_RE = /^[a-z][a-z0-9-]*$/i;

export function categoryText(raw?: string | null, fallback = '规则命中'): string {
  const value = raw?.trim();
  if (!value) return fallback;
  const key = value.toLowerCase();
  if (reviewCategory[key]) return reviewCategory[key];
  if (RAW_SNAKE_RE.test(key) || RAW_ASCII_WORD_RE.test(key)) return fallback;
  return value;
}

/** 判定动作可能来自处置动作，也可能来自显示方式 */
export const actionText = (value: string): string => {
  const key = value?.trim().toLowerCase() ?? '';
  if (!key) return '不处置';
  return (
    moderationAction[value] ??
    moderationAction[key] ??
    displayModes[value] ??
    displayModes[key] ??
    reviewCategory[key] ??
    (key === 'block'
      ? '封禁'
      : key === 'auto_delete'
        ? '自动删帖'
        : key === 'auto_block'
          ? '自动删并封'
          : key === 'send_to_review'
            ? '转入待审'
            : RAW_SNAKE_RE.test(key)
              ? '待复核'
              : value)
  );
};

export const patrolStatusLabel: Record<string, { label: string; tone: Tone }> = {
  dry_run_match: { label: '试跑命中', tone: 'warn' },
  dry_run_matched: { label: '试跑命中', tone: 'warn' },
  enforced: { label: '已执行', tone: 'success' },
  auto_executed: { label: '已执行', tone: 'success' },
  queued_review: { label: '已转待审', tone: 'info' },
  send_to_review: { label: '已转待审', tone: 'info' },
  review_added: { label: '已转待审', tone: 'info' },
  clean: { label: '正常', tone: 'neutral' },
  skipped: { label: '已跳过', tone: 'neutral' },
  paused: { label: '已暂停', tone: 'warn' },
  error: { label: '异常', tone: 'danger' },
  failed: { label: '失败', tone: 'danger' },
  ok: { label: '完成', tone: 'success' },
  success: { label: '完成', tone: 'success' },
  completed: { label: '完成', tone: 'success' },
};

/** 清洗并本地化巡检实时动态：去重 [试跑命中] 与 dry_run_match 等英文枚举 */
export function formatPatrolMessage(raw: string): { badge: string | null; badgeTone: Tone; text: string } {
  let text = (raw ?? '').trim();
  let badge: string | null = null;
  let badgeTone: Tone = 'neutral';

  const prefixMatch = text.match(/^\[(试跑命中|已转待审|已执行|自动处理|已跳过|异常|警告)\]\s*/);
  if (prefixMatch) {
    badge = prefixMatch[1];
    badgeTone =
      badge === '试跑命中'
        ? 'warn'
        : badge === '已转待审'
          ? 'info'
          : badge === '已执行' || badge === '自动处理'
            ? 'success'
            : badge === '异常' || badge === '警告'
              ? 'danger'
              : 'neutral';
    text = text.slice(prefixMatch[0].length);
  }

  for (const [token, info] of Object.entries(patrolStatusLabel)) {
    if (!token.includes('_') && !['clean', 'skipped', 'error', 'failed', 'enforced'].includes(token)) continue;
    const re = new RegExp(`(?:\\s*[·•|:：]\\s*)?\\b${token}\\b`, 'gi');
    if (re.test(text)) {
      if (!badge) {
        badge = info.label;
        badgeTone = info.tone;
        text = text.replace(new RegExp(`(?:\\s*[·•|:：]\\s*)?\\b${token}\\b`, 'gi'), '');
      } else if (badge === info.label) {
        // 与前缀徽章语义重复时直接去除
        text = text.replace(new RegExp(`(?:\\s*[·•|:：]\\s*)?\\b${token}\\b`, 'gi'), '');
      } else {
        text = text.replace(new RegExp(`\\b${token}\\b`, 'gi'), info.label);
      }
    }
  }

  text = text
    .replace(/\s*·\s*·\s*/g, ' · ')
    .replace(/^[·•|:：\s-]+|[·•|:：\s-]+$/g, '')
    .trim();

  return { badge, badgeTone, text: text || badge || '巡检动态' };
}

export const auditActionLabel: Record<string, string> = {
  block_user: '封禁用户',
  unblock_user: '解除封禁',
  delete_thread: '删除主题帖',
  delete_post: '删除回复',
  recover_content: '恢复内容',
  add_loop_ban: '创建循环封禁',
  create_loop_ban: '创建循环封禁',
  update_loop_ban: '更新循环封禁',
  run_loop_ban: '执行循环封禁',
  delete_loop_ban: '删除循环封禁',
  pause_loop_ban: '暂停循环封禁',
  resume_loop_ban: '恢复循环封禁',
  review_approve: '审核删除并封禁',
  review_approve_failed: '审核执行失败',
  review_delete: '审核删除',
  review_dismiss: '审核放行',
  review_dismiss_add_lore: '放行并记入词库',
  batch_ban: '批量封禁',
  create_batch: '创建批量封禁',
  create_batch_ban: '创建批量封禁任务',
  create_batch_loop_ban: '批量封禁并加入循环封禁',
  harvest_forum_candidates: '批量采集贴吧活跃用户与发言样本',
  retry_batch: '重试批量封禁',
  approve_appeal: '通过申诉',
  reject_appeal: '驳回申诉',
  handle_appeals: '处理申诉',
  create_account: '绑定账号',
  update_account: '更新账号',
  delete_account: '移除账号',
  check_account: '检测账号状态',
  save_preset: '保存策略方案',
  delete_preset: '删除策略方案',
  save_lore: '保存吧规词条',
  delete_lore: '删除吧规词条',
  save_cleaner: '保存文本清洗',
  delete_cleaner: '删除文本清洗',
  import_rules: '导入规则包',
  export_rules: '导出规则包',
  assistant_confirm_approve: '确认助手操作',
  assistant_confirm_reject: '取消助手操作',
  patrol_run: '执行自动巡检',
  follow_user: '关注用户',
  unfollow_user: '取消关注用户',
  create_thread_bump: '创建定时维护',
  update_thread_bump: '更新定时维护',
  delete_thread_bump: '删除定时维护',
  pause_thread_bump: '暂停定时维护',
  resume_thread_bump: '恢复定时维护',
  run_thread_bump: '执行定时维护',
  thread_bump_created: '创建定时维护',
  thread_bump_updated: '更新定时维护',
  thread_bump_deleted: '删除定时维护',
  thread_bump_paused: '暂停定时维护',
  thread_bump_resumed: '恢复定时维护',
  thread_bump_executed: '定时维护已执行',
  thread_bump_halted: '定时维护已自动暂停',
  patrol_pause: '暂停自动巡检',
  patrol_resume: '恢复自动巡检',
  circuit_breaker_reset: '解除保护暂停',
  create_channel: '添加提醒渠道',
  delete_channel: '删除提醒渠道',
  update_assistant_config: '更新助手设置',
  save_provider: '保存模型配置',
  delete_provider: '删除模型配置',
};

function resolveForumName(raw: string, forums: Pick<Forum, 'fid' | 'fname'>[]): string {
  if (/^\d+$/.test(raw)) {
    const found = forums.find((f) => String(f.fid) === raw);
    if (found) return found.fname.endsWith('吧') ? found.fname : `${found.fname}吧`;
    return '';
  }
  return raw.endsWith('吧') ? raw : `${raw}吧`;
}

const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function resolveAccountName(
  raw: string,
  accounts: Pick<Account, 'id' | 'label' | 'nick_name' | 'user_name'>[],
): string | null {
  const key = raw.trim();
  if (!key) return null;
  const hit = accounts.find((a) => a.id === key);
  if (!hit) return null;
  return hit.nick_name?.trim() || hit.label?.trim() || hit.user_name?.trim() || null;
}

/** 把原始审计 action + target（如 unblock_user + 1001:月光晒台）转成自然中文 */
export function formatAuditEvent(
  action: string,
  target: string,
  forums: Pick<Forum, 'fid' | 'fname'>[],
  accounts: Pick<Account, 'id' | 'label' | 'nick_name' | 'user_name'>[] = [],
): { text: string; forumLabel: string | null } {
  const key = action.trim().toLowerCase();
  const rawTarget = (target ?? '').trim();
  let forumLabel: string | null = null;
  let subject = rawTarget;

  if (rawTarget.includes(':')) {
    const parts = rawTarget.split(':');
    const head = parts[0].trim();
    const resolved = resolveForumName(head, forums);
    const resolvedAcc = resolveAccountName(head, accounts);
    if (resolved) forumLabel = resolved;
    else if (resolvedAcc) forumLabel = resolvedAcc;
    else if (!/^\d+$/.test(head) && !UUID_RE.test(head)) forumLabel = head;
    subject = parts.slice(1).join(':').trim();
  }
  const subjectAcc = resolveAccountName(subject, accounts);
  if (subjectAcc) subject = subjectAcc;
  else if (UUID_RE.test(subject)) subject = '账号';

  const label = auditActionLabel[key] ?? (RAW_SNAKE_RE.test(key) ? '执行了操作' : action);

  if (key === 'unblock_user' && subject) {
    return { text: `解除了对「${subject}」的封禁`, forumLabel };
  }
  if (key === 'block_user' && subject) {
    return { text: `封禁了「${subject}」`, forumLabel };
  }
  if (key === 'delete_thread') {
    return { text: /^\d+$/.test(subject) || !subject ? '删除了主题帖' : `删除了主题帖「${subject}」`, forumLabel };
  }
  if (key === 'delete_post') {
    return { text: '删除了一条回复', forumLabel };
  }
  if (key === 'recover_content') {
    return { text: '恢复了已删内容', forumLabel };
  }
  if ((key === 'add_loop_ban' || key === 'create_loop_ban') && subject) {
    return { text: `将「${subject}」加入循环封禁`, forumLabel };
  }
  if (key === 'delete_loop_ban' && subject) {
    return { text: `删除了「${subject}」的循环封禁`, forumLabel };
  }
  if (key === 'pause_loop_ban' && subject) {
    return { text: `暂停了「${subject}」的循环封禁`, forumLabel };
  }
  if (key === 'resume_loop_ban' && subject) {
    return { text: `恢复了「${subject}」的循环封禁`, forumLabel };
  }
  if (key === 'run_loop_ban' && subject) {
    return { text: `对「${subject}」执行了循环续封`, forumLabel };
  }
  if (key === 'approve_appeal' && subject && !/^\d+$/.test(subject)) {
    return { text: `通过了「${subject}」的申诉`, forumLabel };
  }
  if (key === 'reject_appeal' && subject && !/^\d+$/.test(subject)) {
    return { text: `驳回了「${subject}」的申诉`, forumLabel };
  }
  if (!subject || /^\d+$/.test(subject)) {
    return { text: label, forumLabel };
  }
  return { text: `${label} · ${subject}`, forumLabel };
}

export const protocol: Record<ModelProtocol, { label: string }> = {
  open_ai_compat: { label: 'OpenAI 兼容' },
  anthropic: { label: 'Anthropic' },
  gemini: { label: 'Gemini' },
  ollama: { label: 'Ollama 本机模型' },
};

export const thinkingEffort: Record<ThinkingEffort, string> = {
  auto: '自动',
  off: '关闭',
  low: '低',
  medium: '中',
  high: '高',
};

export const permissionPolicy: Record<PermissionPolicy, string> = {
  direct: '直接执行',
  confirm: '需确认',
  disabled: '禁止',
};

export const permissionDomain: Record<
  AssistantPermissionDomain,
  { label: string; hint: string; write: boolean }
> = {
  browse_read: { label: '逛贴与查询', hint: '看帖、搜索、查用户档案、跳转页面', write: false },
  local_annotation: { label: '本地备注', hint: '备注、标签、白名单、送去规则试跑', write: true },
  moderation_write: { label: '吧务处置', hint: '封禁、批量封禁、删帖、解封、处理申诉', write: true },
  loop_ban_write: { label: '循环封禁', hint: '新建、暂停、修改循封任务', write: true },
  rule_management: { label: '规则与词库', hint: '设计和启停策略方案、词库、文本清洗', write: true },
  notification_config: { label: '提醒设置', hint: '修改提醒渠道与推送规则', write: true },
  embedded_browser: { label: '内嵌网页', hint: '读取并操作你打开的网页标签', write: false },
};

export const notifyEvent: Record<NotificationEventType, string> = {
  review_pending: '有内容待审',
  auto_moderation_executed: '自动处置完成',
  interest_radar_hit: '兴趣雷达命中',
  loop_ban_executed: '循封续期成功',
  loop_ban_failed: '循封续期失败',
  batch_job_finished: '批量任务结束',
  circuit_breaker_tripped: '处置过多已自动刹车',
  account_expired: '账号登录失效',
  sign_daily_summary: '每日签到日报',
  sign_failed: '签到失败提醒',
  thread_bump_executed: '定时维护已执行',
  thread_bump_halted: '定时维护已自动暂停',
};

export const threadBumpStatus: Record<ThreadBumpStatus, { label: string; tone: Tone }> = {
  active: { label: '运行中', tone: 'success' },
  paused: { label: '已暂停', tone: 'neutral' },
  completed: { label: '已完成', tone: 'info' },
  halted_risk: { label: '已自动暂停·需处理', tone: 'warn' },
  halted_deleted: { label: '已自动暂停·需处理', tone: 'warn' },
  halted_muted: { label: '已自动暂停·需处理', tone: 'warn' },
  failed: { label: '已自动暂停·需处理', tone: 'danger' },
};

export const threadBumpHaltedReason: Record<string, string> = {
  halted_risk: '遇到验证码或风控拦截，已自动暂停，绝不自动绕过',
  halted_deleted: '目标帖子可能已删除或锁帖，已自动暂停',
  halted_muted: '账号被禁言或无回帖权限，已自动暂停',
  failed: '连续执行异常，已自动暂停，请检查后再恢复',
};

export interface ChannelField {
  /** 与 crates/engine/src/notify.rs 读取的配置键一致 */
  key: string;
  label: string;
  placeholder?: string;
  /** 服务端不会回传的内容；password 为 true 时输入也打码 */
  hidden?: boolean;
  password?: boolean;
  optional?: boolean;
  type?: 'number' | 'boolean';
}

const secret = (key: string, label: string, extra: Partial<ChannelField> = {}): ChannelField => ({
  key,
  label,
  hidden: true,
  password: true,
  ...extra,
});
const address = (label: string, placeholder: string, optional = false): ChannelField => ({
  key: 'webhook_url',
  label,
  placeholder,
  hidden: true,
  optional,
});

export const channelTypes: Record<NotificationChannelType, { label: string; fields: ChannelField[] }> = {
  desktop_native: { label: '系统通知', fields: [] },
  feishu: {
    label: '飞书',
    fields: [address('机器人地址', 'https://open.feishu.cn/…'), secret('secret', '签名密钥', { optional: true })],
  },
  dingtalk: {
    label: '钉钉',
    fields: [address('机器人地址', 'https://oapi.dingtalk.com/…'), secret('secret', '加签密钥', { optional: true })],
  },
  wecom: { label: '企业微信', fields: [address('机器人地址', 'https://qyapi.weixin.qq.com/…')] },
  telegram: {
    label: 'Telegram',
    fields: [secret('bot_token', '机器人令牌'), { key: 'target_id', label: '会话编号', hidden: true }],
  },
  one_bot: {
    label: 'QQ 机器人（OneBot）',
    fields: [
      address('服务地址', 'http://127.0.0.1:3000'),
      { key: 'target_id', label: '接收的 QQ 号或群号', hidden: true },
      { key: 'is_group', label: '这是群号', type: 'boolean' },
      secret('secret', '访问令牌', { optional: true }),
    ],
  },
  server_chan: { label: 'Server 酱', fields: [secret('send_key', '发送密钥')] },
  push_plus: { label: 'PushPlus', fields: [secret('token', '用户令牌')] },
  bark: {
    label: 'Bark',
    fields: [secret('send_key', '设备密钥'), address('服务地址', 'https://api.day.app', true)],
  },
  smtp_email: {
    label: '邮件',
    fields: [
      { key: 'smtp_host', label: '发信服务器', placeholder: 'smtp.example.com' },
      { key: 'smtp_port', label: '端口', placeholder: '465', type: 'number' },
      { key: 'smtp_username', label: '登录账号' },
      secret('smtp_password', '登录密码或授权码'),
      { key: 'smtp_from', label: '发件地址' },
      { key: 'smtp_to', label: '收件地址' },
    ],
  },
  custom_webhook: {
    label: '自定义地址',
    fields: [address('推送地址', 'https://'), secret('secret', '校验密钥', { optional: true })],
  },
};

export const auditActor: Record<string, string> = {
  user: '你',
  local: '本机',
  scheduler: '定时任务',
  assistant: 'AI 助手',
  patrol: '自动巡检',
  loop_ban: '循环封禁',
};

export const NOTE_COLORS = [
  { id: 'gray', label: '灰', value: '#7a8290' },
  { id: 'red', label: '红', value: '#d64545' },
  { id: 'orange', label: '橙', value: '#d9730d' },
  { id: 'yellow', label: '黄', value: '#b58a00' },
  { id: 'green', label: '绿', value: '#2f9461' },
  { id: 'cyan', label: '青', value: '#1f8f9c' },
  { id: 'blue', label: '蓝', value: '#3b78dd' },
  { id: 'purple', label: '紫', value: '#8a5cd0' },
] as const;

export function noteColor(color: string): string {
  const named = NOTE_COLORS.find((c) => c.id === color)?.value;
  return named ?? (/^#[0-9a-f]{6}$/i.test(color) ? color : NOTE_COLORS[0].value);
}

export const reviewKind = (item: Pick<ReviewQueueItem, 'pid' | 'cid' | 'floor'>): string =>
  item.cid ? '楼中楼' : item.pid && item.floor !== 1 ? `${item.floor ?? ''} 楼`.trim() : '主题帖';

export const footprintSource: Record<FootprintSource, { label: string; tone: Tone }> = {
  public_follow: { label: '公开关注', tone: 'success' },
  probed_level: { label: '定向检测', tone: 'info' },
  history_inferred: { label: '历史检索', tone: 'neutral' },
  search_fallback: { label: '历史检索', tone: 'neutral' },
  local_archive: { label: '本地留档', tone: 'warn' },
  bawu_log: { label: '吧务日志', tone: 'danger' },
};

export const postVisibility: Record<string, { label: string; tone: Tone }> = {
  public: { label: '动态公开', tone: 'success' },
  hidden: { label: '动态已隐藏', tone: 'warn' },
  friends_only: { label: '动态仅好友可见', tone: 'warn' },
  unknown: { label: '动态状态未知', tone: 'neutral' },
};

export const likeVisibility: Record<string, { label: string; tone: Tone }> = {
  public: { label: '关注公开', tone: 'success' },
  hidden: { label: '关注已隐藏', tone: 'warn' },
  friends_only: { label: '关注仅好友可见', tone: 'warn' },
  unknown: { label: '关注状态未知', tone: 'neutral' },
};

export const userMatchKind: Record<string, { label: string; tone: Tone }> = {
  exact: { label: '精确匹配', tone: 'success' },
  fuzzy: { label: '昵称匹配', tone: 'neutral' },
  tieba_uid: { label: '贴吧号', tone: 'info' },
  portrait: { label: '主页标识', tone: 'info' },
  local_alias: { label: '曾用名', tone: 'warn' },
};
