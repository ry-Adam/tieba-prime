//! AI 助手全量原生工具目录（后半：运营、批量治理与高阶扩展工具）

use serde_json::json;
use tieba_prime_domain::AssistantPermissionDomain;

use super::AssistantToolSpec;
use super::tools_catalog::spec;

pub(super) fn tool_catalog_ext() -> Vec<AssistantToolSpec> {
    use AssistantPermissionDomain::*;
    vec![
        // Round 7 只读工具（默认直接执行）
        spec("get_sign_status", "查看各账号今日签到进度与配置", BrowseRead, json!({
            "type": "object",
            "properties": { "account_id": { "type": "string" } }
        })),
        spec("list_bookmarks", "查看本地收藏夹帖子及阅读进度", BrowseRead, json!({
            "type": "object", "properties": {}
        })),
        spec("list_read_history", "查看本地浏览足迹", BrowseRead, json!({
            "type": "object",
            "properties": { "limit": { "type": "integer" } }
        })),
        spec("get_recycle_bin", "查看本吧回收站中的已删帖子", BrowseRead, json!({
            "type": "object",
            "properties": { "fid": { "type": "integer" }, "page": { "type": "integer" } },
            "required": ["fid"]
        })),
        spec("get_forum_blacklist", "查看贴吧级吧务黑名单", BrowseRead, json!({
            "type": "object",
            "properties": { "fid": { "type": "integer" }, "page": { "type": "integer" } },
            "required": ["fid"]
        })),
        spec("get_bawu_stats", "查看本吧吧务近期工作量统计", BrowseRead, json!({
            "type": "object",
            "properties": { "fid": { "type": "integer" } },
            "required": ["fid"]
        })),
        spec("preview_purge_user", "预扫某用户在本吧的历史发帖并生成确认计划", BrowseRead, json!({
            "type": "object",
            "properties": { "fid": { "type": "integer" }, "target": { "type": "string" } },
            "required": ["fid", "target"]
        })),
        // Round 7 写操作工具（默认弹操作确认卡）
        spec("sign_all_forums", "为指定账号执行一键签到全部关注贴吧", ModerationWrite, json!({
            "type": "object",
            "properties": { "account_id": { "type": "string" } }
        })),
        spec("set_thread_good", "为帖子加精或取消加精（需大吧主权限）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "tid": { "type": "integer" },
                "cancel": { "type": "boolean" }
            },
            "required": ["fid", "tid"]
        })),
        spec("set_thread_top", "为帖子置顶或取消置顶（需大吧主权限）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "tid": { "type": "integer" },
                "cancel": { "type": "boolean" }
            },
            "required": ["fid", "tid"]
        })),
        spec("recover_recycle_bin", "批量恢复回收站中的帖子", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "items": { "type": "array" }
            },
            "required": ["fid", "items"]
        })),
        spec("export_thread_archive", "导出整帖到本地存档（Markdown / HTML / JSON）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "tid": { "type": "integer" },
                "format": { "type": "string", "enum": ["markdown", "html", "json"] },
                "lz_only": { "type": "boolean" },
                "include_comments": { "type": "boolean" }
            },
            "required": ["tid", "format"]
        })),
        spec("quick_mute_browse", "一键在逛吧视图中屏蔽指定用户或相似词", RuleManagement, json!({
            "type": "object",
            "properties": {
                "kind": { "type": "string", "enum": ["user", "keyword"] },
                "value": { "type": "string" },
                "fid": { "type": "integer" }
            },
            "required": ["kind", "value"]
        })),
        // 高风险批量写操作：强制弹出操作确认卡
        spec("purge_user_execute", "执行已预扫的清空违规者本吧历史计划（强制确认）", ModerationWrite, json!({
            "type": "object",
            "properties": { "fid": { "type": "integer" }, "plan_id": { "type": "string" } },
            "required": ["fid", "plan_id"]
        })),
        spec("unfollow_forums_execute", "执行已预览的批量取关贴吧计划（强制确认）", ModerationWrite, json!({
            "type": "object",
            "properties": { "account_id": { "type": "string" }, "plan_id": { "type": "string" } },
            "required": ["account_id", "plan_id"]
        })),
        spec("self_posts_delete", "执行已扫描的清理本人历史发帖计划（强制确认）", ModerationWrite, json!({
            "type": "object",
            "properties": { "account_id": { "type": "string" }, "plan_id": { "type": "string" } },
            "required": ["account_id", "plan_id"]
        })),
        // 合规定时维护与本地离线存档工具
        spec("list_thread_bumps", "查看当前账号或指定贴吧的定时维护计划", BrowseRead, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "tid": { "type": "integer" },
                "status": { "type": "string" }
            }
        })),
        spec("create_thread_bump", "为本人发帖或管辖吧帖子创建低频定时维护计划（强制确认）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "tid": { "type": "integer" },
                "interval_hours": { "type": "integer", "minimum": 6 },
                "max_rounds": { "type": "integer" },
                "messages": { "type": "array", "items": { "type": "string" } },
                "account_id": { "type": "string" }
            },
            "required": ["fid", "tid", "messages"]
        })),
        spec("update_thread_bump", "修改或暂停/恢复已有定时维护计划（强制确认）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "id": { "type": "string" },
                "interval_hours": { "type": "integer", "minimum": 6 },
                "max_rounds": { "type": "integer" },
                "messages": { "type": "array", "items": { "type": "string" } },
                "status": { "type": "string", "enum": ["active", "paused"] }
            },
            "required": ["id"]
        })),
        spec("run_thread_bump_now", "立即执行一次指定定时维护计划（强制确认）", ModerationWrite, json!({
            "type": "object",
            "properties": { "id": { "type": "string" } },
            "required": ["id"]
        })),
        spec("search_local_archives", "检索本地离线存档中的帖子与回复", BrowseRead, json!({
            "type": "object",
            "properties": {
                "q": { "type": "string" },
                "fid": { "type": "integer" },
                "limit": { "type": "integer" }
            },
            "required": ["q"]
        })),
        spec("sync_thread_archive", "增量同步指定帖子的新增楼层到本地离线存档", BrowseRead, json!({
            "type": "object",
            "properties": {
                "tid": { "type": "integer" },
                "max_pages": { "type": "integer" }
            },
            "required": ["tid"]
        })),
        // Round 9：历史智能分析（本吧分析口径 / 关联贴吧标签 / 规则初筛 / 深度语义分析）
        spec("get_forum_analysis_profile", "读取指定贴吧的历史智能分析口径（未配置时回退全局默认）", BrowseRead, json!({
            "type": "object",
            "properties": { "fid": { "type": "integer" } },
            "required": ["fid"]
        })),
        spec("analyze_user_history_quick", "对指定用户执行零模型额度的规则初筛历史智能分析", BrowseRead, json!({
            "type": "object",
            "properties": {
                "portrait": { "type": "string" },
                "fid": { "type": "integer" },
                "force_refresh": { "type": "boolean" }
            },
            "required": ["portrait", "fid"]
        })),
        spec("draft_forum_analysis_profile", "根据吧务自然语言描述起草本吧分析口径草案（不自动保存，可选样本用户试跑）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "fname": { "type": "string" },
                "instruction": { "type": "string" },
                "sample_portraits": { "type": "array", "items": { "type": "string" } }
            },
            "required": ["fid", "instruction"]
        })),
        spec("save_forum_analysis_profile", "保存或更新本吧分析口径与关联贴吧标签（需操作确认卡确认）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "profile": { "type": "object" }
            },
            "required": ["fid", "profile"]
        })),
        spec("analyze_user_history_deep", "对指定用户执行深度语义历史智能分析（消耗模型额度，需操作确认卡确认）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "portrait": { "type": "string" },
                "fid": { "type": "integer" },
                "force_refresh": { "type": "boolean" }
            },
            "required": ["portrait", "fid"]
        })),

        // --- Wave 10H: 贴吧原生互动与社交写操作 (6) ---
        spec("create_thread", "在指定贴吧发表新主题帖（需操作确认卡确认）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "贴吧编号" },
                "title": { "type": "string", "description": "主题帖标题" },
                "content": { "type": "string", "description": "主题帖正文内容" },
                "fname": { "type": "string", "description": "可选，贴吧名称" }
            },
            "required": ["fid", "title", "content"]
        })),
        spec("reply_thread", "在指定帖子回帖或回复指定楼层/楼中楼（需操作确认卡确认）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "tid": { "type": "integer", "description": "主题帖编号" },
                "content": { "type": "string", "description": "回复正文内容" },
                "fid": { "type": "integer", "description": "可选，贴吧编号" },
                "quote_pid": { "type": "integer", "description": "可选，要回复的楼层编号" },
                "reply_sub_pid": { "type": "integer", "description": "可选，要回复的楼中楼编号" }
            },
            "required": ["tid", "content"]
        })),
        spec("toggle_agree", "为主题帖、楼层或楼中楼点赞或取消点赞", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "tid": { "type": "integer", "description": "主题帖编号" },
                "fid": { "type": "integer", "description": "可选，贴吧编号" },
                "pid": { "type": "integer", "description": "可选，楼层编号" },
                "spid": { "type": "integer", "description": "可选，楼中楼编号" },
                "cancel": { "type": "boolean", "description": "可选，true 为取消点赞，默认 false" }
            },
            "required": ["tid"]
        })),
        spec("toggle_follow_forum", "关注或取消关注指定贴吧", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "贴吧编号" },
                "follow": { "type": "boolean", "description": "true 为关注，false 为取消关注" },
                "fname": { "type": "string", "description": "可选，贴吧名称" }
            },
            "required": ["fid", "follow"]
        })),
        spec("toggle_follow_user", "关注或取消关注指定用户", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "portrait": { "type": "string", "description": "用户标识或昵称" },
                "follow": { "type": "boolean", "description": "true 为关注，false 为取消关注" }
            },
            "required": ["portrait", "follow"]
        })),
        spec("toggle_bookmark", "收藏或取消收藏指定帖子", LocalAnnotation, json!({
            "type": "object",
            "properties": {
                "tid": { "type": "integer", "description": "主题帖编号" },
                "save": { "type": "boolean", "description": "true 为收藏，false 为取消收藏" },
                "fid": { "type": "integer", "description": "可选，贴吧编号" },
                "fname": { "type": "string", "description": "可选，贴吧名称" },
                "title": { "type": "string", "description": "可选，帖子标题" }
            },
            "required": ["tid", "save"]
        })),

        // --- Wave 10H: 消息通知与贴吧私信 (5) ---
        spec("get_messages_summary", "查看未读消息汇总与吧务待办数量", BrowseRead, json!({
            "type": "object",
            "properties": {
                "account_id": { "type": "string", "description": "可选，指定账号编号" }
            }
        })),
        spec("get_messages_list", "读取互动消息（回复/@我/点赞/粉丝）或官方与吧主通知", BrowseRead, json!({
            "type": "object",
            "properties": {
                "kind": { "type": "string", "enum": ["replies", "mentions", "agrees", "fans", "official"], "description": "消息分类" },
                "page": { "type": "integer", "description": "可选，页码，默认 1" },
                "category": { "type": "string", "enum": ["all", "bazhu", "system", "activity"], "description": "可选，仅 official 分类有效：全部/吧主/系统/活动" }
            },
            "required": ["kind"]
        })),
        spec("list_private_message_contacts", "读取贴吧私信会话列表", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "account_id": { "type": "string", "description": "可选，指定账号编号" }
            }
        })),
        spec("get_private_message_history", "读取与指定用户的贴吧私信聊天记录", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "chat_uid": { "type": "integer", "description": "对方用户数字编号" },
                "limit": { "type": "integer", "description": "可选，返回条数上限" }
            },
            "required": ["chat_uid"]
        })),
        spec("send_private_message", "向指定用户发送贴吧私信（高危外发，强制弹操作确认卡）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "chat_uid": { "type": "integer", "description": "对方用户数字编号" },
                "content": { "type": "string", "description": "私信正文内容" },
                "portrait": { "type": "string", "description": "可选，对方用户标识" }
            },
            "required": ["chat_uid", "content"]
        })),

        // --- Wave 10H: 发现浏览、全站检索与用户关系链 (7) ---
        spec("get_home_feed", "读取贴吧首页个性化推荐流", BrowseRead, json!({
            "type": "object",
            "properties": {
                "pn": { "type": "integer", "description": "可选，页码，默认 1" }
            }
        })),
        spec("get_hot_topics", "读取贴吧热议榜；传入 topic_id 或 topic_name 时返回该话题详情与热议帖", BrowseRead, json!({
            "type": "object",
            "properties": {
                "topic_id": { "type": "integer", "description": "可选，话题编号" },
                "topic_name": { "type": "string", "description": "可选，话题名称" }
            }
        })),
        spec("search_forums_and_users", "全站搜索贴吧或搜索用户", BrowseRead, json!({
            "type": "object",
            "properties": {
                "kind": { "type": "string", "enum": ["forums", "users"], "description": "搜索目标：forums（贴吧）或 users（用户）" },
                "keyword": { "type": "string", "description": "搜索关键词" },
                "page": { "type": "integer", "description": "可选，页码，默认 1" }
            },
            "required": ["kind", "keyword"]
        })),
        spec("get_post_comments", "分页读取指定楼层的全部楼中楼回复", BrowseRead, json!({
            "type": "object",
            "properties": {
                "tid": { "type": "integer", "description": "主题帖编号" },
                "pid": { "type": "integer", "description": "楼层编号" },
                "page": { "type": "integer", "description": "可选，页码，默认 1" },
                "fid": { "type": "integer", "description": "可选，贴吧编号" }
            },
            "required": ["tid", "pid"]
        })),
        spec("get_me_profile", "查看当前登录账号资料与发帖、关注、粉丝、关注贴吧统计", BrowseRead, json!({
            "type": "object",
            "properties": {
                "account_id": { "type": "string", "description": "可选，指定账号编号" }
            }
        })),
        spec("get_user_relations", "查看指定用户的关注列表或粉丝列表", BrowseRead, json!({
            "type": "object",
            "properties": {
                "portrait": { "type": "string", "description": "用户标识或编号" },
                "kind": { "type": "string", "enum": ["follows", "fans"], "description": "关系类型：follows（关注）或 fans（粉丝）" },
                "page": { "type": "integer", "description": "可选，页码，默认 1" }
            },
            "required": ["portrait", "kind"]
        })),
        spec("probe_user_forums", "对隐藏贴吧列表的用户执行贴吧活跃交叉探测", BrowseRead, json!({
            "type": "object",
            "properties": {
                "portrait": { "type": "string", "description": "用户标识" },
                "fids": { "type": "array", "items": { "type": "integer" }, "description": "可选，优先探测的贴吧编号列表" },
                "top_n": { "type": "integer", "description": "可选，最多返回的结果条数" }
            },
            "required": ["portrait"]
        })),

        // --- Wave 10H: 吧务专项、巡检控制、回放试跑、批量与账号维护补全 (15) ---
        spec("list_forum_blocks", "查看指定管辖吧当前封禁名单", BrowseRead, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "贴吧编号" },
                "page": { "type": "integer", "description": "可选，页码，默认 1" },
                "query": { "type": "string", "description": "可选，按用户名或昵称筛选" }
            },
            "required": ["fid"]
        })),
        spec("list_forum_appeals", "查看指定管辖吧待处理封禁申诉列表", BrowseRead, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "贴吧编号" },
                "page": { "type": "integer", "description": "可选，页码，默认 1" }
            },
            "required": ["fid"]
        })),
        spec("get_moderation_reminders", "查看全部管辖吧的待审复核与封禁申诉提醒汇总", BrowseRead, json!({
            "type": "object",
            "properties": {}
        })),
        spec("manage_forum_blacklist", "将指定用户加入或移出本吧黑名单", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "贴吧编号" },
                "action": { "type": "string", "enum": ["add", "remove"], "description": "add 为拉黑，remove 为移出黑名单" },
                "target": { "type": "string", "description": "目标用户标识、编号或昵称" }
            },
            "required": ["fid", "action", "target"]
        })),
        spec("preview_blacklist_sync", "预览跨吧黑名单同步计划并生成 plan_id（不实际写线上）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "source_fid": { "type": "integer", "description": "源贴吧编号" },
                "target_fids": { "type": "array", "items": { "type": "integer" }, "description": "目标贴吧编号列表" }
            },
            "required": ["source_fid", "target_fids"]
        })),
        spec("execute_blacklist_sync", "执行跨吧黑名单同步计划（强制弹操作确认卡）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "plan_id": { "type": "string", "description": "由 preview_blacklist_sync 生成的计划编号" }
            },
            "required": ["plan_id"]
        })),
        spec("get_patrol_status", "查看全局与指定贴吧的自动巡检状态、近期巡检记录与熔断状态", BrowseRead, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "可选，指定贴吧编号" }
            }
        })),
        spec("control_patrol", "暂停或恢复全局巡检、重置某吧熔断、或更新指定贴吧的自动巡检开关/绑定策略/巡检间隔", RuleManagement, json!({
            "type": "object",
            "properties": {
                "action": { "type": "string", "enum": ["pause", "resume", "reset_circuit_breaker", "update_forum"], "description": "控制动作" },
                "fid": { "type": "integer", "description": "重置熔断或更新单吧巡检时必填的贴吧编号" },
                "patrol_enabled": { "type": "boolean", "description": "可选，是否开启本吧自动巡检" },
                "active_preset_id": { "type": "string", "description": "可选，绑定的策略方案编号" },
                "patrol_interval_secs": { "type": "integer", "description": "可选，巡检间隔秒数" }
            },
            "required": ["action"]
        })),
        spec("replay_forum_rules", "对指定贴吧最近 N 帖（默认 20 帖）执行真实规则回放试跑，不写线上状态", BrowseRead, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "贴吧编号" },
                "preset_id": { "type": "string", "description": "可选，指定策略方案编号，默认使用本吧已绑定方案" },
                "limit": { "type": "integer", "description": "可选，回放帖数，默认 20，上限 20" },
                "run_llm": { "type": "boolean", "description": "可选，是否对变化条目补跑模型判定，默认 false" }
            },
            "required": ["fid"]
        })),
        spec("list_batch_jobs", "查看批量封禁等后台批处理任务与进度", BrowseRead, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "可选，按贴吧编号筛选" },
                "limit": { "type": "integer", "description": "可选，返回条数上限" }
            }
        })),
        spec("retry_batch_job", "重试批量任务中执行失败的目标", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "job_id": { "type": "string", "description": "批量任务编号" }
            },
            "required": ["job_id"]
        })),
        spec("sign_single_forum", "为指定单个贴吧执行今日签到", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "贴吧编号" },
                "fname": { "type": "string", "description": "可选，贴吧名称" },
                "account_id": { "type": "string", "description": "可选，指定账号编号" }
            },
            "required": ["fid"]
        })),
        spec("preview_unfollow_forums", "按等级上限预览可批量取关的贴吧并生成 plan_id（自动保护管辖吧，不实际执行）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "account_id": { "type": "string", "description": "可选，指定账号编号" },
                "max_level": { "type": "integer", "description": "可选，仅筛选等级不超过该值的贴吧" }
            }
        })),
        spec("scan_self_posts", "扫描本人历史发帖与回复并生成可清理 plan_id（不实际删除）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "account_id": { "type": "string", "description": "可选，指定账号编号" },
                "fid": { "type": "integer", "description": "可选，限定贴吧编号" },
                "keyword": { "type": "string", "description": "可选，按标题或正文关键词筛选" },
                "max_pages": { "type": "integer", "description": "可选，扫描页数上限，默认 2" }
            }
        })),
        spec("sync_account_forums", "触发同步当前账号关注的贴吧列表与吧务身份", BrowseRead, json!({
            "type": "object",
            "properties": {
                "account_id": { "type": "string", "description": "可选，指定账号编号" }
            }
        })),

        // --- Wave 10H: Wave 10G 分层黑话词库包与「教 AI 一句」 (4) ---
        spec("list_knowledge_packs", "查看 6 套内置黑话词库包的全局或本吧生效状态及本吧专属词条数", BrowseRead, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "可选，指定贴吧编号查看本吧覆盖状态" }
            }
        })),
        spec("toggle_knowledge_pack", "在全局或指定贴吧开启或关闭某套内置黑话词库包", RuleManagement, json!({
            "type": "object",
            "properties": {
                "pack_id": { "type": "string", "description": "内置词库包编号" },
                "enabled": { "type": "boolean", "description": "true 为启用，false 为停用" },
                "fid": { "type": "integer", "description": "可选，指定贴吧编号仅调整该吧覆盖状态" }
            },
            "required": ["pack_id", "enabled"]
        })),
        spec("reset_knowledge_pack", "将指定内置黑话词库包恢复为默认词条", RuleManagement, json!({
            "type": "object",
            "properties": {
                "pack_id": { "type": "string", "description": "内置词库包编号" },
                "fid": { "type": "integer", "description": "可选，指定贴吧编号" }
            },
            "required": ["pack_id"]
        })),
        spec("teach_knowledge", "根据自然语言教学或纠偏说明起草结构化黑话或本吧语境词条草稿（绝不静默写库，确认后再保存）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "instruction": { "type": "string", "description": "要教给 AI 的黑话含义、本吧语境或防误伤纠偏说明" },
                "fid": { "type": "integer", "description": "可选，限定为某个贴吧的专属词条" },
                "sample_text": { "type": "string", "description": "可选，附带一条真实帖子或回复示例" }
            },
            "required": ["instruction"]
        })),

        // --- Wave 10I: 应用内统一能力动态发现与受控调用 (2) ---
        spec("discover_capabilities", "实时检索当前版本所有已开放的应用接口、路径模板、参数提示与权限要求", BrowseRead, json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "可选，按关键词检索接口标题、简介或路径" },
                "category": { "type": "string", "description": "可选，按业务分类筛选（如浏览、吧务、规则、消息、私信、词库）" },
                "method": { "type": "string", "enum": ["GET", "POST", "PUT", "PATCH", "DELETE"], "description": "可选，按请求方法筛选" },
                "limit": { "type": "integer", "description": "可选，返回条数上限，默认 20，最大 50" }
            }
        })),
        spec("invoke_app_api", "按能力注册表受控调用已开放的应用接口（运行时严格按目标接口能力域、只读总闸与操作确认卡校验，黑名单敏感接口一律拦截）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "method": { "type": "string", "enum": ["GET", "POST", "PUT", "PATCH", "DELETE"], "description": "请求方法" },
                "path": { "type": "string", "description": "以 /api/ 开头的应用接口路径（不含域名与查询串）" },
                "query": { "type": "object", "description": "可选，查询参数键值对" },
                "body": { "type": "object", "description": "可选，JSON 请求体（写接口使用）" }
            },
            "required": ["method", "path"]
        })),
        // 角色卡工坊（仅在预设开启 rpBuilder 步骤时注入 LLM 工具表）
        spec("rp_list_assets", "盘点当前账号下的角色卡、用户人设、世界书包摘要与样本条目（只读）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "pack_id": { "type": "string", "description": "可选，指定世界书包 ID 以返回其中样本条目" },
                "sample_limit": { "type": "integer", "description": "可选，每个世界书包返回的样本条目数量，默认 10，最大 30" }
            }
        })),
        spec("rp_save_character", "创建或更新自定义角色卡（禁止直接覆盖 builtin-* 内置角色卡，请使用新 ID 或先克隆）", RuleManagement, json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "可选，自定义角色卡 ID（新建时可省略自动生成；禁止以 builtin- 开头）" },
                "name": { "type": "string", "description": "角色名称" },
                "description": { "type": "string", "description": "角色核心设定（建议三段式因果链，避免空泛形容词）" },
                "personality": { "type": "string", "description": "可选，性格摘要与边界" },
                "scenario": { "type": "string", "description": "可选，默认场景背景" },
                "first_mes": { "type": "string", "description": "可选，开场白" },
                "mes_example": { "type": "string", "description": "可选，对话示例（用 <START> 分段）" },
                "system_prompt": { "type": "string", "description": "可选，角色专属系统指令" },
                "post_history_instructions": { "type": "string", "description": "可选，尾注指令" },
                "creator_notes": { "type": "string", "description": "可选，创作说明" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": "可选，标签列表" },
                "bound_lore_pack_ids": { "type": "array", "items": { "type": "string" }, "description": "可选，绑定的世界书包 ID 列表" },
                "alternate_greetings": { "type": "array", "items": { "type": "string" }, "description": "可选，备用开场白列表" }
            },
            "required": ["name", "description"]
        })),
        spec("rp_save_lore_entry", "在指定世界书包中创建或更新一条非百科世界书条目（若包不存在将自动创建元信息；禁止直接写入 builtin-* 内置词库包）", RuleManagement, json!({
            "type": "object",
            "properties": {
                "pack_id": { "type": "string", "description": "目标世界书包 ID（禁止以 builtin- 开头）" },
                "pack_name": { "type": "string", "description": "可选，新建世界书包时的显示名称" },
                "id": { "type": "string", "description": "可选，条目 ID（省略则自动生成）" },
                "title": { "type": "string", "description": "条目标题" },
                "content": { "type": "string", "description": "条目正文（建议 80–260 token，短而锐、非百科）" },
                "primary_keywords": { "type": "array", "items": { "type": "string" }, "description": "主触发关键词（自然对话词/短语）" },
                "secondary_keywords": { "type": "array", "items": { "type": "string" }, "description": "可选，二级条件关键词" },
                "secondary_logic": { "type": "string", "enum": ["and_any", "and_all", "not_any", "not_all"], "description": "可选，二级词逻辑" },
                "always_active": { "type": "boolean", "description": "可选，是否常驻蓝灯" },
                "position": { "type": "string", "enum": ["before_char", "after_char", "at_depth"], "description": "可选，注入位置" },
                "depth": { "type": "integer", "description": "可选，at_depth 深度（0..=20，默认 4）" },
                "role": { "type": "string", "enum": ["system", "user", "assistant"], "description": "可选，注入角色" },
                "priority": { "type": "integer", "description": "可选，优先级（默认 100）" },
                "category": { "type": "string", "description": "可选，分类（如 memory/relation/core/scene/rule）" },
                "sticky": { "type": "integer", "description": "可选，触发后持续注入的轮数（情绪弧线建议 3–5）" },
                "cooldown": { "type": "integer", "description": "可选，失效后禁止再次触发的轮数" },
                "delay": { "type": "integer", "description": "可选，会话进行到第几轮之前不触发" },
                "exclude_recursion": { "type": "boolean", "description": "可选，是否禁止被其他条目递归激活" },
                "prevent_recursion": { "type": "boolean", "description": "可选，是否禁止自身正文触发其他条目递归" }
            },
            "required": ["pack_id", "title", "content"]
        })),
        spec("rp_delete_lore_entry", "按 ID 删除自定义世界书条目（禁止直接删除 builtin-* 内置词库包内的条目，请先克隆）", RuleManagement, json!({
            "type": "object",
            "properties": {
                "entry_id": { "type": "string", "description": "待删除的世界书条目 ID" }
            },
            "required": ["entry_id"]
        })),
    ]
}
