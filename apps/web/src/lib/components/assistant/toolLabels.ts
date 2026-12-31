/**
 * 助手执行步骤的自然中文映射与耗时/摘要清洗（兜底旧历史记录，确保界面绝不裸露英文工具名与原始结构源码）。
 */

export const TOOL_LABELS_ZH: Record<string, string> = {
  // 贴吧阅读与检索（基础）
  search_threads: '搜索贴吧帖子',
  get_forum_threads: '读取本吧帖子列表',
  harvest_forum_candidates: '批量采集贴吧活跃用户与发言样本',
  get_thread_posts: '查看帖子楼层',
  get_thread_detail: '查看帖子详情',
  search_forum: '搜索本吧帖子',
  inspect_images: '查看图片内容',

  // 用户资料、画像与本地标注
  get_user_profile: '查看用户资料',
  get_user_history: '查询用户历史记录',
  get_user_posts: '查询用户历史记录',
  get_user_dossier: '查询用户资料与历史',
  analyze_user_history_quick: '快速初筛用户成分',
  analyze_user_history_deep: '深度分析用户历史',
  search_users: '搜索用户',
  set_user_note: '更新用户备注',
  add_user_tag: '添加用户标签',
  toggle_whitelist: '调整白名单状态',
  quick_mute_browse: '添加逛吧本地屏蔽',
  toggle_bookmark: '收藏或取消收藏帖子',

  // 吧务治理、巡检与规则
  get_managed_forums: '读取已绑定贴吧',
  list_forums: '读取已绑定贴吧',
  get_bawu_info: '查看吧务与管理日志',
  get_bawu_stats: '查看吧务统计报表',
  get_recycle_bin: '查看本吧回收站',
  get_forum_blacklist: '查看本吧黑名单',
  get_review_queue: '查看巡检复核队列',
  list_reviews: '查看待审列表',
  list_rules: '读取策略方案与词库',
  list_loop_bans: '查看循环封禁任务',
  list_notification_channels: '查看提醒渠道配置',
  search_past_conversations: '检索历史对话记录',
  search_local_archives: '检索本地离线归档',
  sync_thread_archive: '同步帖子本地存档',
  export_thread_archive: '导出帖子离线归档',
  test_rule_preview: '试跑规则样例',
  test_rule_on_sample: '规则试跑与对比回放',
  preview_purge_user: '预览清空用户历史',
  list_thread_bumps: '查看定时维护计划',
  get_forum_analysis_profile: '读取本吧分析口径',
  draft_forum_analysis_profile: '起草本吧分析口径',
  get_sign_status: '查看今日签到状态',
  list_bookmarks: '查看帖子收藏夹',
  list_read_history: '查看浏览历史',

  // 写操作与处置确认
  ban_user: '封禁用户',
  block_user: '封禁用户',
  unban_user: '解封用户',
  unblock_user: '解封用户',
  create_batch_ban: '创建批量封禁任务',
  create_batch_loop_ban: '批量封禁并加入循环封禁',
  delete_post: '删除楼层回复',
  delete_thread: '删除主题帖',
  delete_content: '删除内容',
  process_review_item: '处理复核队列条目',
  handle_appeal: '处理封禁申诉',
  create_loop_ban: '创建循环封禁',
  update_loop_ban: '更新循环封禁任务',
  pause_loop_ban: '暂停循环封禁任务',
  resume_loop_ban: '恢复循环封禁任务',
  delete_loop_ban: '删除循环封禁任务',
  create_rule_preset: '创建策略方案',
  update_rule_preset: '更新策略方案',
  upsert_rule_preset: '保存策略方案',
  save_rule_preset: '保存策略方案',
  delete_rule_preset: '删除策略方案',
  toggle_rule_preset: '启停策略方案',
  create_lore_entry: '新增吧规词库条目',
  update_lore_entry: '更新吧规词库条目',
  upsert_lore_entry: '保存吧规词库条目',
  save_lore_entry: '保存吧规词库条目',
  delete_lore_entry: '删除吧规词库条目',
  upsert_text_cleaner: '保存文本清洗规则',
  delete_text_cleaner: '删除文本清洗规则',
  upsert_notification_channel: '配置提醒渠道',
  upsert_notification_route: '配置提醒路由',
  test_notification_channel: '测试提醒渠道',
  open_embedded_url: '在内嵌网页打开链接',
  read_embedded_page_summary: '读取内嵌网页摘要',
  sign_all_forums: '一键签到关注贴吧',
  set_thread_good: '加精或取消精华',
  set_thread_top: '置顶或取消置顶',
  recover_recycle_bin: '恢复回收站内容',
  purge_user_execute: '执行清空用户历史',
  unfollow_forums_execute: '执行批量取关贴吧',
  self_posts_delete: '执行清理本人历史',
  create_thread_bump: '创建定时维护计划',
  update_thread_bump: '更新定时维护计划',
  run_thread_bump_now: '立即执行定时维护',
  save_forum_analysis_profile: '保存本吧分析口径',

  // 贴吧原生互动与社交写操作
  create_thread: '发表新主题帖',
  reply_thread: '回复帖子或楼层',
  toggle_agree: '点赞或取消点赞',
  toggle_follow_forum: '关注或取关贴吧',
  toggle_follow_user: '关注或取关用户',

  // 消息通知与贴吧私信
  get_messages_summary: '查看未读消息汇总',
  get_messages_list: '查看互动消息与通知',
  list_private_message_contacts: '查看私信会话列表',
  get_private_message_history: '查看私信聊天记录',
  send_private_message: '发送贴吧私信',

  // 发现浏览、全站检索与用户关系链
  get_home_feed: '读取首页推荐流',
  get_hot_topics: '查看贴吧热议榜',
  search_forums_and_users: '搜索贴吧或用户',
  get_post_comments: '查看楼层全部楼中楼',
  get_me_profile: '查看当前账号资料',
  get_user_relations: '查看用户关注与粉丝',
  probe_user_forums: '交叉探测隐藏贴吧',

  // 吧务专项、巡检控制、回放试跑、批量与账号维护
  list_forum_blocks: '查看本吧封禁名单',
  list_forum_appeals: '查看本吧封禁申诉',
  get_moderation_reminders: '查看吧务待办提醒',
  manage_forum_blacklist: '管理本吧黑名单',
  preview_blacklist_sync: '预览跨吧黑名单同步',
  execute_blacklist_sync: '执行跨吧黑名单同步',
  get_patrol_status: '查看自动巡检状态',
  control_patrol: '控制自动巡检与熔断',
  replay_forum_rules: '回放试跑本吧规则',
  list_batch_jobs: '查看批量任务进度',
  retry_batch_job: '重试失败的批量任务',
  sign_single_forum: '签到指定贴吧',
  preview_unfollow_forums: '预览批量取关贴吧',
  scan_self_posts: '扫描本人历史发帖',
  sync_account_forums: '同步关注吧与吧务身份',

  // 分层黑话词库包与教 AI 一句
  list_knowledge_packs: '查看内置黑话词库包',
  toggle_knowledge_pack: '开关内置黑话词库包',
  reset_knowledge_pack: '恢复词库包默认词条',
  teach_knowledge: '起草黑话与语境词条',

  // 角色卡与世界书创作工具
  rp_list_assets: '查看角色卡与世界书',
  rp_save_character: '创建/更新角色卡',
  rp_save_lore_entry: '创建/更新世界书词条',
  rp_delete_lore_entry: '删除世界书词条',

  // 动态能力发现与受控调用
  discover_capabilities: '检索可用接口',
  invoke_app_api: '调用应用接口',
};

const RAW_IDENTIFIER_RE = /^[a-z][a-z0-9_.-]*$/i;

/** 将任意后端步骤名与兜底英文名转为自然中文 */
export function humanToolLabel(toolName: string, label?: string | null): string {
  const cleanLabel = label?.trim() ?? '';
  if (cleanLabel && !RAW_IDENTIFIER_RE.test(cleanLabel)) {
    return cleanLabel;
  }
  const byName = TOOL_LABELS_ZH[toolName.trim()];
  if (byName) return byName;
  if (cleanLabel && TOOL_LABELS_ZH[cleanLabel]) {
    return TOOL_LABELS_ZH[cleanLabel];
  }
  return '查询贴吧数据';
}

/** 统一格式化单步/总耗时（兼容 number 与 bigint） */
export function formatDurationMs(raw: number | bigint | null | undefined): string {
  if (raw === null || raw === undefined) return '';
  const ms = typeof raw === 'bigint' ? Number(raw) : raw;
  if (!Number.isFinite(ms) || ms <= 0) return '';
  if (ms >= 1000) return `${(ms / 1000).toFixed(1)}s`;
  return `${Math.round(ms)}ms`;
}

export type NormalizedStepStatus = 'running' | 'done' | 'confirm' | 'error';

export function normalizeStepStatus(step: { ok?: boolean; status?: string | null }): NormalizedStepStatus {
  const raw = step.status?.trim().toLowerCase();
  if (raw === 'running' || raw === 'pending') return 'running';
  if (raw === 'confirm' || raw === 'waiting' || raw === 'needs_confirm') return 'confirm';
  if (raw === 'error' || raw === 'failed' || raw === 'denied') return 'error';
  if (raw === 'done' || raw === 'ok' || raw === 'success') return 'done';
  return step.ok === false ? 'error' : 'done';
}

const KEY_LABELS: Record<string, string> = {
  fname: '贴吧',
  fid: '贴吧编号',
  tid: '帖子编号',
  pid: '楼层编号',
  query: '关键词',
  page: '页码',
  day: '封禁天数',
  reason: '理由',
  target: '对象',
  portrait: '用户',
  user_name: '用户',
  nick_name: '昵称',
  count: '数量',
  total: '总数',
  scanned_threads: '扫描帖数',
  also_block_now: '立即执行首轮封禁',
  evidence: '判定依据',
};

/** 清洗旧历史记录里的原始对象字符串，避免界面露出花括号与英文字段名 */
export function cleanStepSummary(raw: string | null | undefined): string {
  const text = raw?.trim() ?? '';
  if (!text) return '';
  if ((text.startsWith('{') && text.endsWith('}')) || (text.startsWith('[') && text.endsWith(']'))) {
    try {
      const parsed: unknown = JSON.parse(text);
      if (parsed && typeof parsed === 'object' && !Array.isArray(parsed)) {
        const parts = Object.entries(parsed as Record<string, unknown>)
          .filter(([, v]) => v !== null && v !== undefined && v !== '')
          .slice(0, 4)
          .map(([k, v]) => {
            const label = KEY_LABELS[k];
            const val = typeof v === 'string' || typeof v === 'number' || typeof v === 'boolean' ? String(v) : '已设置';
            return label ? `${label}：${val}` : val;
          });
        if (parts.length) return parts.join(' · ');
      }
      if (Array.isArray(parsed)) {
        return `共 ${parsed.length} 项`;
      }
    } catch {
      // 不是合法对象串，继续按普通文本返回
    }
  }
  return text.replace(/\s+/g, ' ').trim();
}

const TOOL_NAME_RE = new RegExp(
  `\\b(${Object.keys(TOOL_LABELS_ZH)
    .sort((a, b) => b.length - a.length)
    .map((name) => name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
    .join('|')})\\b`,
  'g',
);

const PARAM_LABELS: Record<string, string> = {
  fid: '贴吧编号',
  fname: '贴吧名称',
  tid: '帖子编号',
  pid: '楼层编号',
  cid: '回复编号',
  query: '关键词',
  page: '页码',
  account_id: '账号',
};

/** 清洗错误原因里的英文工具名/参数名，界面绝不露出内部函数名 */
export function humanizeErrorText(raw: string | null | undefined): string {
  const text = cleanStepSummary(raw);
  if (!text) return '';
  let out = text.replace(TOOL_NAME_RE, (name) => TOOL_LABELS_ZH[name] ?? '贴吧操作');
  out = out.replace(/工具「([^」]+)」/g, '步骤「$1」');
  // 参数名包裹在「」里时转成中文描述（保留原始标识仅在未知时兜底去掉）
  out = out.replace(/参数「([a-z][a-z0-9_]*)」/gi, (whole, key: string) => {
    const label = PARAM_LABELS[key.toLowerCase()];
    return label ? `参数「${label}」` : whole;
  });
  return out;
}
