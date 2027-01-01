//! 工具中文标签、入参摘要、确认卡预览规范化与操作标题生成

use serde_json::{Value, json};

use crate::guardrails::redact_sensitive_value;
use crate::llm::ASSISTANT_MAX_IMAGES;

/// 面向用户的自然中文工具步骤名称（绝不向界面直接裸露英文函数名）
pub fn tool_label_zh(tool_name: &str) -> Option<&'static str> {
    match tool_name {
        // BrowseRead (基础)
        "web_search" => Some("联网搜索"),
        "fetch_web_page" => Some("读取网页内容"),
        "search_threads" => Some("搜索贴吧帖子"),
        "get_forum_threads" => Some("读取本吧帖子列表"),
        "harvest_forum_candidates" => Some("批量采集贴吧活跃候选用户"),
        "get_thread_posts" => Some("查看帖子楼层"),
        "inspect_images" => Some("查看图片内容"),
        "get_user_profile" => Some("查看用户资料"),
        "get_user_posts" => Some("查询用户历史记录"),
        "get_managed_forums" => Some("读取已绑定贴吧"),
        "get_bawu_info" => Some("查看吧务与管理日志"),
        "get_review_queue" => Some("查看巡检复核队列"),
        "list_rules" => Some("读取策略方案与词库"),
        "list_loop_bans" => Some("查看循环封禁任务"),
        "list_notification_channels" => Some("查看提醒渠道配置"),
        "search_past_conversations" => Some("检索历史对话记录"),
        "test_rule_preview" => Some("试跑规则样例"),
        // LocalAnnotation
        "set_user_note" => Some("更新用户备注"),
        "add_user_tag" => Some("添加用户标签"),
        "toggle_whitelist" => Some("调整白名单状态"),
        "quick_mute_browse" => Some("添加逛吧本地屏蔽"),
        "toggle_bookmark" => Some("收藏或取消收藏帖子"),
        // ModerationWrite
        "block_user" => Some("封禁用户"),
        "unblock_user" => Some("解封用户"),
        "create_batch_ban" => Some("创建批量封禁任务"),
        "create_batch_loop_ban" => Some("批量封禁并加入循环封禁"),
        "delete_post" => Some("删除楼层回复"),
        "delete_thread" => Some("删除主题帖"),
        "process_review_item" => Some("处理复核队列条目"),
        "handle_appeal" => Some("处理封禁申诉"),
        "sign_all_forums" => Some("一键签到关注贴吧"),
        "set_thread_good" => Some("加精或取消精华"),
        "set_thread_top" => Some("置顶或取消置顶"),
        "recover_recycle_bin" => Some("恢复回收站内容"),
        "purge_user_execute" => Some("执行清空用户历史"),
        "unfollow_forums_execute" => Some("执行批量取关贴吧"),
        "self_posts_delete" => Some("执行清理本人历史"),
        // LoopBanWrite
        "create_loop_ban" => Some("创建循环封禁任务"),
        "update_loop_ban" => Some("更新循环封禁任务"),
        "pause_loop_ban" => Some("暂停循环封禁任务"),
        "resume_loop_ban" => Some("恢复循环封禁任务"),
        "delete_loop_ban" => Some("删除循环封禁任务"),
        // RuleManagement
        "create_rule_preset" => Some("创建策略方案"),
        "update_rule_preset" => Some("更新策略方案"),
        "upsert_rule_preset" => Some("保存策略方案"),
        "delete_rule_preset" => Some("删除策略方案"),
        "toggle_rule_preset" => Some("启停策略方案"),
        "create_lore_entry" => Some("新增吧规词库条目"),
        "update_lore_entry" => Some("更新吧规词库条目"),
        "upsert_lore_entry" => Some("保存吧规词库条目"),
        "delete_lore_entry" => Some("删除吧规词库条目"),
        "upsert_text_cleaner" => Some("保存文本清洗规则"),
        "delete_text_cleaner" => Some("删除文本清洗规则"),
        "test_rule_on_sample" => Some("规则试跑与对比回放"),
        // NotificationConfig
        "upsert_notification_channel" => Some("配置提醒渠道"),
        "upsert_notification_route" => Some("配置提醒路由"),
        "test_notification_channel" => Some("测试提醒渠道"),
        // EmbeddedBrowser
        "open_embedded_url" => Some("在内嵌网页打开链接"),
        "read_embedded_page_summary" => Some("读取内嵌网页摘要"),
        // Round 7 & 8 & 9
        "get_sign_status" => Some("查看今日签到状态"),
        "list_bookmarks" => Some("查看帖子收藏夹"),
        "list_read_history" => Some("查看浏览历史"),
        "get_recycle_bin" => Some("查看本吧回收站"),
        "get_forum_blacklist" => Some("查看本吧黑名单"),
        "get_bawu_stats" => Some("查看吧务统计报表"),
        "preview_purge_user" => Some("预览清空用户历史"),
        "export_thread_archive" => Some("导出帖子离线归档"),
        "list_thread_bumps" => Some("查看定时维护计划"),
        "create_thread_bump" => Some("创建定时维护计划"),
        "update_thread_bump" => Some("更新定时维护计划"),
        "run_thread_bump_now" => Some("立即执行定时维护"),
        "search_local_archives" => Some("检索本地离线归档"),
        "sync_thread_archive" => Some("同步帖子本地存档"),
        "get_forum_analysis_profile" => Some("读取本吧分析口径"),
        "analyze_user_history_quick" => Some("快速初筛用户成分"),
        "draft_forum_analysis_profile" => Some("起草本吧分析口径"),
        "save_forum_analysis_profile" => Some("保存本吧分析口径"),
        "analyze_user_history_deep" => Some("深度分析用户历史"),
        // Wave 10H: 贴吧原生互动与社交写操作
        "create_thread" => Some("发表新主题帖"),
        "reply_thread" => Some("回复帖子或楼层"),
        "toggle_agree" => Some("点赞或取消点赞"),
        "toggle_follow_forum" => Some("关注或取关贴吧"),
        "toggle_follow_user" => Some("关注或取关用户"),
        // Wave 10H: 消息通知与贴吧私信
        "get_messages_summary" => Some("查看未读消息汇总"),
        "get_messages_list" => Some("查看互动消息与通知"),
        "list_private_message_contacts" => Some("查看私信会话列表"),
        "get_private_message_history" => Some("查看私信聊天记录"),
        "send_private_message" => Some("发送贴吧私信"),
        // Wave 10H: 发现浏览、全站检索与用户关系链
        "get_home_feed" => Some("读取首页推荐流"),
        "get_hot_topics" => Some("查看贴吧热议榜"),
        "search_forums_and_users" => Some("搜索贴吧或用户"),
        "get_post_comments" => Some("查看楼层全部楼中楼"),
        "get_me_profile" => Some("查看当前账号资料"),
        "get_user_relations" => Some("查看用户关注与粉丝"),
        "probe_user_forums" => Some("交叉探测隐藏贴吧"),
        // Wave 10H: 吧务专项、巡检控制、回放试跑、批量与账号维护
        "list_forum_blocks" => Some("查看本吧封禁名单"),
        "list_forum_appeals" => Some("查看本吧封禁申诉"),
        "get_moderation_reminders" => Some("查看吧务待办提醒"),
        "manage_forum_blacklist" => Some("管理本吧黑名单"),
        "preview_blacklist_sync" => Some("预览跨吧黑名单同步"),
        "execute_blacklist_sync" => Some("执行跨吧黑名单同步"),
        "get_patrol_status" => Some("查看自动巡检状态"),
        "control_patrol" => Some("控制自动巡检与熔断"),
        "replay_forum_rules" => Some("回放试跑本吧规则"),
        "list_batch_jobs" => Some("查看批量任务进度"),
        "retry_batch_job" => Some("重试失败的批量任务"),
        "sign_single_forum" => Some("签到指定贴吧"),
        "preview_unfollow_forums" => Some("预览批量取关贴吧"),
        "scan_self_posts" => Some("扫描本人历史发帖"),
        "sync_account_forums" => Some("同步关注吧与吧务身份"),
        // Wave 10H: 分层黑话词库包与教 AI 一句
        "list_knowledge_packs" => Some("查看内置黑话词库包"),
        "toggle_knowledge_pack" => Some("开关内置黑话词库包"),
        "reset_knowledge_pack" => Some("恢复词库包默认词条"),
        "teach_knowledge" => Some("起草黑话与语境词条"),
        // Wave 10I: 动态能力发现与受控调用
        "discover_capabilities" => Some("检索可用接口"),
        "invoke_app_api" => Some("调用应用接口"),
        // W77b: 角色卡工坊原生工具
        "rp_list_assets" => Some("盘点角色卡与世界书资产"),
        "rp_save_character" => Some("保存角色卡"),
        "rp_save_lore_entry" => Some("保存世界书条目"),
        "rp_delete_lore_entry" => Some("删除世界书条目"),
        _ => None,
    }
}

/// 生成面向用户的人类可读中文入参摘要（绝不输出原始 JSON 或敏感凭据）
pub fn summarize_tool_input(tool_name: &str, args: &Value) -> Option<String> {
    match tool_name {
        "get_forum_threads" => {
            let fname = args.get("fname").and_then(Value::as_str).unwrap_or("").trim();
            let fid = args.get("fid").and_then(Value::as_i64).filter(|&v| v > 0);
            let page = args.get("page").and_then(Value::as_u64).unwrap_or(1);
            if !fname.is_empty() {
                Some(format!("{fname}吧 · 第 {page} 页"))
            } else if let Some(id) = fid {
                Some(format!("贴吧 #{id} · 第 {page} 页"))
            } else {
                Some(format!("第 {page} 页"))
            }
        }
        "harvest_forum_candidates" => {
            let forum = args
                .get("forum_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .map(|s| s.trim_end_matches('吧').trim())
                .filter(|s| !s.is_empty())
                .map(|n| format!("{n}吧"))
                .or_else(|| args.get("fid").and_then(Value::as_i64).map(|fid| format!("贴吧 #{fid}")))?;
            let max_users = args.get("max_users").and_then(Value::as_u64).unwrap_or(25);
            Some(format!("{forum} · 最多 {max_users} 人"))
        }
        "create_batch_loop_ban" => {
            let fid = args.get("fid").and_then(Value::as_i64)?;
            let forum = extract_forum_display_name(args)
                .map(|n| format!("{n}吧"))
                .unwrap_or_else(|| format!("贴吧 #{fid}"));
            let count = args.get("targets").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
            let day = args.get("day").and_then(Value::as_u64).unwrap_or(90);
            Some(format!("{forum} · {count} 人 · {day} 天循封"))
        }
        "search_threads" => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("").trim();
            let fname = args.get("fname").and_then(Value::as_str).unwrap_or("").trim();
            match (fname.is_empty(), q.is_empty()) {
                (false, false) => Some(format!("{fname}吧 · 关键词「{q}」")),
                (true, false) => Some(format!("关键词「{q}」")),
                (false, true) => Some(format!("{fname}吧")),
                (true, true) => None,
            }
        }
        "get_thread_posts" => {
            let tid = args.get("tid").and_then(Value::as_i64)?;
            let page = args.get("page").and_then(Value::as_u64).unwrap_or(1);
            Some(format!("帖子 #{tid} · 第 {page} 页"))
        }
        "inspect_images" => {
            let url_count = args
                .get("urls")
                .and_then(Value::as_array)
                .map(|a| a.len().min(ASSISTANT_MAX_IMAGES))
                .unwrap_or(0);
            let tid = args.get("tid").and_then(Value::as_i64);
            let pid = args.get("pid").and_then(Value::as_i64);
            if url_count > 0 {
                Some(format!("{url_count} 张帖子图片"))
            } else if let Some(tid) = tid {
                if let Some(pid) = pid {
                    Some(format!("帖子 #{tid} 楼层 #{pid} 配图"))
                } else {
                    Some(format!("帖子 #{tid} 配图"))
                }
            } else {
                None
            }
        }
        "get_user_profile" | "get_user_posts" | "analyze_user_history_deep" => {
            let target = args
                .get("target")
                .or_else(|| args.get("portrait"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if target.is_empty() {
                None
            } else {
                Some(format!("用户「{target}」"))
            }
        }
        "block_user" => {
            let target = args.get("target").and_then(Value::as_str).unwrap_or("").trim();
            let day = args.get("day").and_then(Value::as_u64).unwrap_or(1);
            if target.is_empty() {
                None
            } else {
                Some(format!("封禁「{target}」{day} 天"))
            }
        }
        "delete_post" => args
            .get("pid")
            .and_then(Value::as_i64)
            .map(|pid| format!("楼层 #{pid}")),
        "delete_thread" => args
            .get("tid")
            .and_then(Value::as_i64)
            .map(|tid| format!("主题帖 #{tid}")),
        "search_past_conversations" => args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|q| format!("检索「{q}」")),
        "create_thread" => {
            let title = args.get("title").and_then(Value::as_str).unwrap_or("").trim();
            let fname = args.get("fname").and_then(Value::as_str).unwrap_or("").trim();
            if !fname.is_empty() && !title.is_empty() {
                Some(format!("{fname}吧 · 「{title}」"))
            } else if !title.is_empty() {
                Some(format!("标题「{title}」"))
            } else {
                args.get("fid").and_then(Value::as_i64).map(|fid| format!("贴吧 #{fid}"))
            }
        }
        "reply_thread" => {
            let tid = args.get("tid").and_then(Value::as_i64)?;
            if let Some(pid) = args.get("quote_pid").and_then(Value::as_i64) {
                Some(format!("帖子 #{tid} · 回复楼层 #{pid}"))
            } else {
                Some(format!("帖子 #{tid}"))
            }
        }
        "toggle_agree" => {
            let tid = args.get("tid").and_then(Value::as_i64)?;
            let verb = if args.get("cancel").and_then(Value::as_bool).unwrap_or(false) {
                "取消点赞"
            } else {
                "点赞"
            };
            Some(format!("{verb}帖子 #{tid}"))
        }
        "toggle_follow_forum" => {
            let verb = if args.get("follow").and_then(Value::as_bool).unwrap_or(true) {
                "关注"
            } else {
                "取关"
            };
            let fname = args.get("fname").and_then(Value::as_str).unwrap_or("").trim();
            if !fname.is_empty() {
                Some(format!("{verb}{fname}吧"))
            } else {
                args.get("fid").and_then(Value::as_i64).map(|fid| format!("{verb}贴吧 #{fid}"))
            }
        }
        "toggle_follow_user" => {
            let verb = if args.get("follow").and_then(Value::as_bool).unwrap_or(true) {
                "关注"
            } else {
                "取关"
            };
            args.get("portrait")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|p| format!("{verb}用户「{p}」"))
        }
        "toggle_bookmark" => {
            let tid = args.get("tid").and_then(Value::as_i64)?;
            let verb = if args.get("save").and_then(Value::as_bool).unwrap_or(true) {
                "收藏"
            } else {
                "取消收藏"
            };
            Some(format!("{verb}帖子 #{tid}"))
        }
        "get_messages_list" => {
            let kind_zh = match args.get("kind").and_then(Value::as_str).unwrap_or("") {
                "replies" => "回复我的",
                "mentions" => "@我的",
                "agrees" => "点赞我的",
                "fans" => "新增粉丝",
                "official" => "官方与吧主通知",
                _ => "互动消息",
            };
            let page = args.get("page").and_then(Value::as_u64).unwrap_or(1);
            Some(format!("{kind_zh} · 第 {page} 页"))
        }
        "get_private_message_history" | "send_private_message" => args
            .get("chat_uid")
            .and_then(Value::as_i64)
            .map(|uid| format!("会话对象 #{uid}")),
        "get_home_feed" => {
            let pn = args.get("pn").and_then(Value::as_u64).unwrap_or(1);
            Some(format!("第 {pn} 页"))
        }
        "get_hot_topics" => {
            let name = args.get("topic_name").and_then(Value::as_str).unwrap_or("").trim();
            if !name.is_empty() {
                Some(format!("话题「{name}」"))
            } else if let Some(id) = args.get("topic_id").and_then(Value::as_i64) {
                Some(format!("话题 #{id}"))
            } else {
                Some("全站热议榜".to_string())
            }
        }
        "search_forums_and_users" => {
            let kind = match args.get("kind").and_then(Value::as_str).unwrap_or("") {
                "users" => "搜用户",
                _ => "搜贴吧",
            };
            let kw = args.get("keyword").and_then(Value::as_str).unwrap_or("").trim();
            if kw.is_empty() {
                Some(kind.to_string())
            } else {
                Some(format!("{kind}「{kw}」"))
            }
        }
        "get_post_comments" => {
            let tid = args.get("tid").and_then(Value::as_i64)?;
            let pid = args.get("pid").and_then(Value::as_i64)?;
            let page = args.get("page").and_then(Value::as_u64).unwrap_or(1);
            Some(format!("帖子 #{tid} · 楼层 #{pid} · 第 {page} 页"))
        }
        "get_user_relations" => {
            let portrait = args.get("portrait").and_then(Value::as_str).unwrap_or("").trim();
            let kind = if args.get("kind").and_then(Value::as_str) == Some("fans") {
                "粉丝"
            } else {
                "关注"
            };
            if portrait.is_empty() {
                None
            } else {
                Some(format!("用户「{portrait}」的{kind}"))
            }
        }
        "probe_user_forums" => args
            .get("portrait")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|p| format!("探测用户「{p}」活跃贴吧")),
        "list_forum_blocks" | "list_forum_appeals" | "replay_forum_rules" => {
            let fid = args.get("fid").and_then(Value::as_i64)?;
            Some(format!("贴吧 #{fid}"))
        }
        "manage_forum_blacklist" => {
            let fid = args.get("fid").and_then(Value::as_i64)?;
            let target = args.get("target").and_then(Value::as_str).unwrap_or("").trim();
            let verb = if args.get("action").and_then(Value::as_str) == Some("remove") {
                "移出黑名单"
            } else {
                "加入黑名单"
            };
            Some(format!("贴吧 #{fid} · {verb}「{target}」"))
        }
        "preview_blacklist_sync" => {
            let src = args.get("source_fid").and_then(Value::as_i64)?;
            let cnt = args
                .get("target_fids")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            Some(format!("源吧 #{src} → {cnt} 个目标吧"))
        }
        "execute_blacklist_sync" => args
            .get("plan_id")
            .and_then(Value::as_str)
            .map(|id| format!("同步计划 {id}")),
        "get_patrol_status" => args
            .get("fid")
            .and_then(Value::as_i64)
            .map(|fid| format!("贴吧 #{fid}")),
        "control_patrol" => {
            let act = match args.get("action").and_then(Value::as_str).unwrap_or("") {
                "pause" => "暂停全局巡检",
                "resume" => "恢复全局巡检",
                "reset_circuit_breaker" => "重置贴吧熔断",
                "update_forum" => "更新本吧巡检配置",
                _ => "巡检控制",
            };
            if let Some(fid) = args.get("fid").and_then(Value::as_i64) {
                Some(format!("{act} · 贴吧 #{fid}"))
            } else {
                Some(act.to_string())
            }
        }
        "retry_batch_job" => args
            .get("job_id")
            .and_then(Value::as_str)
            .map(|id| format!("批量任务 {id}")),
        "sign_single_forum" => {
            let fname = args.get("fname").and_then(Value::as_str).unwrap_or("").trim();
            if !fname.is_empty() {
                Some(format!("{fname}吧"))
            } else {
                args.get("fid").and_then(Value::as_i64).map(|fid| format!("贴吧 #{fid}"))
            }
        }
        "preview_unfollow_forums" => args
            .get("max_level")
            .and_then(Value::as_u64)
            .map(|lv| format!("筛选 ≤ {lv} 级贴吧")),
        "scan_self_posts" => {
            let kw = args.get("keyword").and_then(Value::as_str).unwrap_or("").trim();
            if !kw.is_empty() {
                Some(format!("关键词「{kw}」"))
            } else {
                args.get("fid").and_then(Value::as_i64).map(|fid| format!("限定贴吧 #{fid}"))
            }
        }
        "list_knowledge_packs" => args
            .get("fid")
            .and_then(Value::as_i64)
            .map(|fid| format!("贴吧 #{fid}")),
        "toggle_knowledge_pack" | "reset_knowledge_pack" => args
            .get("pack_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|id| format!("词库包「{id}」")),
        "teach_knowledge" => args
            .get("instruction")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                let brief: String = s.chars().take(20).collect();
                if brief.chars().count() < s.chars().count() {
                    format!("「{brief}…」")
                } else {
                    format!("「{brief}」")
                }
            }),
        "discover_capabilities" => {
            let query = args.get("query").and_then(Value::as_str).unwrap_or("").trim();
            let category = args.get("category").and_then(Value::as_str).unwrap_or("").trim();
            match (category.is_empty(), query.is_empty()) {
                (false, false) => Some(format!("分类「{category}」 · 「{query}」")),
                (false, true) => Some(format!("分类「{category}」")),
                (true, false) => Some(format!("关键词「{query}」")),
                (true, true) => Some("全部开放接口".to_string()),
            }
        }
        "invoke_app_api" => {
            let method = args
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("GET")
                .trim()
                .to_ascii_uppercase();
            let path = args.get("path").and_then(Value::as_str).unwrap_or("").trim();
            if path.is_empty() {
                None
            } else {
                Some(format!("{method} {path}"))
            }
        }
        _ => None,
    }
}

pub(super) fn normalize_confirm_preview(action_name: &str, preview: &Value) -> Value {
    if action_name != "create_batch_loop_ban" {
        return preview.clone();
    }
    let mut out = preview.clone();
    if let Some(obj) = out.as_object_mut() {
        let day = obj.get("day").and_then(Value::as_u64).unwrap_or(90) as u32;
        if !obj.contains_key("day") {
            obj.insert("day".to_string(), json!(day));
        }
        if !obj.contains_key("interval_hours") {
            let default_hours = if day >= 2 { (day - 1).saturating_mul(24) } else { 23 };
            obj.insert("interval_hours".to_string(), json!(default_hours));
        }
        if !obj.contains_key("also_block_now") {
            obj.insert("also_block_now".to_string(), json!(true));
        }
        if let Some(arr) = obj.get_mut("targets").and_then(Value::as_array_mut) {
            for item in arr.iter_mut() {
                if let Some(raw) = item.as_str() {
                    *item = json!({ "target": raw.trim() });
                }
            }
        }
    }
    out
}

pub(super) fn extract_forum_display_name(args: &Value) -> Option<String> {
    args.get("fname")
        .or_else(|| args.get("forum_name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .map(|s| s.trim_end_matches('吧').trim())
        .filter(|s| !s.is_empty() && !s.starts_with("fid_"))
        .map(ToString::to_string)
}

pub(super) fn summarize_action(action_name: &str, args: &Value) -> String {
    match action_name {
        "block_user" => {
            let target = args.get("target").and_then(Value::as_str).unwrap_or("未知用户");
            let day = args.get("day").and_then(Value::as_u64).unwrap_or(0);
            let count = args
                .get("fids")
                .and_then(Value::as_array)
                .map(Vec::len)
                .unwrap_or(0);
            format!("在 {count} 个管辖吧封禁「{target}」{day} 天")
        }
        "create_batch_ban" => {
            let fid = args.get("fid").and_then(Value::as_i64).unwrap_or(0);
            let forum_label = extract_forum_display_name(args)
                .map(|n| format!(" {n}吧 "))
                .unwrap_or_else(|| format!("贴吧 #{fid} "));
            let day = args.get("day").and_then(Value::as_u64).unwrap_or(1);
            let count = args.get("targets").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
            let loop_suffix = if args
                .get("also_add_loop_ban")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                "并加入自动循环封禁"
            } else {
                ""
            };
            format!("在{forum_label}批量封禁 {count} 名用户 {day} 天{loop_suffix}")
        }
        "create_batch_loop_ban" => {
            let fid = args.get("fid").and_then(Value::as_i64).unwrap_or(0);
            let forum_label = extract_forum_display_name(args)
                .map(|n| format!(" {n}吧 "))
                .unwrap_or_else(|| format!("贴吧 #{fid} "));
            let day = args.get("day").and_then(Value::as_u64).unwrap_or(90);
            let also_block_now = args.get("also_block_now").and_then(Value::as_bool).unwrap_or(true);
            let targets = args.get("targets").and_then(Value::as_array);
            let count = targets.map(Vec::len).unwrap_or(0);
            let preview_names: Vec<String> = targets
                .into_iter()
                .flatten()
                .take(5)
                .filter_map(|item| {
                    if let Some(s) = item.as_str() {
                        let t = s.trim();
                        (!t.is_empty()).then(|| t.to_string())
                    } else {
                        item.get("nick_name")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .or_else(|| {
                                item.get("target")
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                            })
                            .map(ToString::to_string)
                    }
                })
                .collect();
            let preview = if preview_names.is_empty() {
                String::new()
            } else if count > preview_names.len() {
                format!("（{} 等 {} 人）", preview_names.join("、"), count)
            } else {
                format!("（{}）", preview_names.join("、"))
            };
            let mode = if also_block_now {
                format!("立即封禁 {day} 天并加入自动循环封禁")
            } else {
                format!("加入 {day} 天自动循环封禁队列")
            };
            format!("在{forum_label}对 {count} 名用户{mode}{preview}")
        }
        "delete_post" => {
            let pid = args.get("pid").and_then(Value::as_i64).unwrap_or(0);
            format!("删除楼层回复 #{pid}")
        }
        "delete_thread" => {
            let tid = args.get("tid").and_then(Value::as_i64).unwrap_or(0);
            format!("删除主题帖 #{tid}")
        }
        "upsert_notification_channel" => {
            let name = args
                .get("channel")
                .and_then(|c| c.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("通知渠道");
            let kind = args
                .get("channel")
                .and_then(|c| c.get("kind"))
                .and_then(Value::as_str)
                .unwrap_or("未知类型");
            format!("配置通知渠道「{name}」（{kind}，敏感凭据已脱敏）")
        }
        "upsert_notification_route" => {
            let name = args
                .get("route")
                .and_then(|r| r.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("提醒路由");
            format!("配置提醒路由「{name}」")
        }
        "create_thread" => {
            let fid = args.get("fid").and_then(Value::as_i64).unwrap_or(0);
            let title = args.get("title").and_then(Value::as_str).unwrap_or("无标题");
            format!("在贴吧 #{fid} 发表新主题帖「{title}」")
        }
        "reply_thread" => {
            let tid = args.get("tid").and_then(Value::as_i64).unwrap_or(0);
            let content = args.get("content").and_then(Value::as_str).unwrap_or("");
            let brief: String = content.trim().chars().take(28).collect();
            format!("在帖子 #{tid} 回复「{brief}」")
        }
        "send_private_message" => {
            let uid = args.get("chat_uid").and_then(Value::as_i64).unwrap_or(0);
            let content = args.get("content").and_then(Value::as_str).unwrap_or("");
            let brief: String = content.trim().chars().take(28).collect();
            format!("向用户 #{uid} 发送私信「{brief}」")
        }
        "execute_blacklist_sync" => {
            let plan_id = args.get("plan_id").and_then(Value::as_str).unwrap_or("");
            format!("执行跨吧黑名单同步计划（{plan_id}）")
        }
        "manage_forum_blacklist" => {
            let fid = args.get("fid").and_then(Value::as_i64).unwrap_or(0);
            let target = args.get("target").and_then(Value::as_str).unwrap_or("未知用户");
            let verb = if args.get("action").and_then(Value::as_str) == Some("remove") {
                "移出黑名单"
            } else {
                "加入黑名单"
            };
            format!("在贴吧 #{fid} 将「{target}」{verb}")
        }
        _ => {
            let label = tool_label_zh(action_name).unwrap_or(action_name);
            format!(
                "请求执行「{label}」（参数预览：{}）",
                redact_sensitive_value(args)
            )
        }
    }

}
