//! AI 助手全量原生工具目录（前半：核心读写与配置工具）

use serde_json::{Value, json};
use tieba_prime_domain::AssistantPermissionDomain;

use super::AssistantToolSpec;
use super::tools_catalog_ext::tool_catalog_ext;

/// 助手原生动作全目录
pub fn tool_catalog() -> Vec<AssistantToolSpec> {
    use AssistantPermissionDomain::*;
    let mut tools = vec![
        // BrowseRead (11)
        spec("search_threads", "在指定贴吧或全站搜索主题帖（同时检索本地归档）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "搜索关键词" },
                "fid": { "type": "integer", "description": "可选，限定贴吧 ID" },
                "fname": { "type": "string", "description": "可选，限定贴吧名" },
                "sort": { "type": "string", "enum": ["relevance", "time_desc", "reply_desc"] },
                "page": { "type": "integer", "description": "页码，默认 1" }
            },
            "required": ["query"]
        })),
        spec(
            "web_search",
            "联网搜索公开网页与百科信息（仅当当前预设开启「联网搜索」开关时可用）。用于查询游戏台词、作品出处、历史事件、百科常识、实时新闻或贴吧站外资料。",
            BrowseRead,
            json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "搜索关键词或问题（支持中英文）" },
                    "limit": { "type": "integer", "description": "返回结果条数（默认 6，最多 10）" }
                },
                "required": ["query"]
            }),
        ),
        spec(
            "fetch_web_page",
            "抓取指定公开网页的纯文本正文摘要（仅当当前预设开启「联网搜索」开关时可用）。用于在 web_search 返回链接后进一步核实具体网页内容。",
            BrowseRead,
            json!({
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "要抓取的公开 http/https 网址" },
                    "max_chars": { "type": "integer", "description": "最多返回正文字符数（默认 4000，最多 10000）" }
                },
                "required": ["url"]
            }),
        ),
        spec("get_forum_threads", "读取某个贴吧的最新或精华主题帖列表（支持传贴吧名 fname 或贴吧编号 fid）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "fname": { "type": "string", "description": "贴吧名（与 fid 二选一）" },
                "fid": { "type": "integer", "description": "贴吧编号（与 fname 二选一）" },
                "tab": { "type": "string", "description": "列表分类：all / good" },
                "page": { "type": "integer" }
            }
        })),
        spec("harvest_forum_candidates", "批量采集指定贴吧（含未关注贴吧）近期活跃发帖/回帖候选用户及其本吧与跨吧历史发言样本，用于精准甄别立场并排除反串/抨击/路过用户", BrowseRead, json!({
            "type": "object",
            "properties": {
                "forum_name": { "type": "string", "description": "贴吧名称（自动兼容带或不带「吧」字后缀，支持未关注贴吧，与 fid 二选一）" },
                "fid": { "type": "integer", "description": "贴吧编号 fid（与 forum_name 二选一）" },
                "pages": { "type": "integer", "minimum": 1, "maximum": 5, "description": "抓取该吧帖子列表页数（1~5，默认 2）" },
                "max_threads": { "type": "integer", "minimum": 0, "maximum": 15, "description": "额外并发深入抓取首页楼层的活跃帖数量（0~15，默认 8）" },
                "max_users": { "type": "integer", "minimum": 1, "maximum": 50, "description": "去重后最多返回的候选活跃用户数（1~50，默认 25）" },
                "sample_posts_per_user": { "type": "integer", "minimum": 0, "maximum": 10, "description": "每人并发抓取的跨吧近期历史发言样本数（0~10，默认 5；0 表示仅收集本吧发言样本）" },
                "exclude_managed_mods": { "type": "boolean", "description": "是否跳过该吧吧务/小吧主（默认 true）" },
                "target_forum_fid": { "type": "integer", "description": "可选，拟处置的管辖吧编号 fid；提供后自动标注每位候选人是否在保护白名单与是否已在该吧循封名单中" }
            }
        })),
        spec("get_thread_posts", "读取指定主题帖的楼层与楼中楼回复（如楼层含图片且用户问及画面内容，请继续调用 inspect_images 查看图片）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "tid": { "type": "integer", "description": "主题帖 ID" },
                "page": { "type": "integer" }
            },
            "required": ["tid"]
        })),
        spec("inspect_images", "查看帖子或楼层中的真实图片内容（用于鉴违规、辨鬼图、提取截图文字；支持传入图片链接或帖子 ID，单次最多 4 张）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "urls": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "可选，待查看的贴吧图片链接列表（最多 4 张）"
                },
                "tid": { "type": "integer", "description": "可选，未传 urls 时自动提取该主题帖的配图" },
                "pid": { "type": "integer", "description": "可选，配合 tid 仅提取指定楼层的配图" },
                "question": { "type": "string", "description": "可选，本次看图关注重点，如「辨别是否违规/鬼图/提取图中文字」" }
            }
        })),
        spec("get_user_profile", "查询目标用户自身资料卡片、按等级排序的公开关注贴吧，以及与当前登录操作者管辖贴吧的独立权限校验（绝不可将操作者角色当成目标用户身份）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "target": { "type": "string", "description": "用户标识、链接或昵称" }
            },
            "required": ["target"]
        })),
        spec("get_user_posts", "查询目标用户近期发帖与本地留痕记录（时间已格式化为北京时间 UTC+8 并附带基于 IP 属地的时区推断）", BrowseRead, json!({
            "type": "object",
            "properties": {
                "portrait": { "type": "string", "description": "用户标识" },
                "page": { "type": "integer" }
            },
            "required": ["portrait"]
        })),
        spec("get_managed_forums", "列出当前登录操作者（你自己）绑定或管辖的所有贴吧与操作者自身吧务身份", BrowseRead, json!({
            "type": "object", "properties": {}
        })),
        spec("get_bawu_info", "查询指定贴吧的吧务团队与近期管理日志", BrowseRead, json!({
            "type": "object",
            "properties": { "fid": { "type": "integer" } },
            "required": ["fid"]
        })),
        spec("get_review_queue", "读取巡检待复核队列", BrowseRead, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "status": { "type": "string" }
            }
        })),
        spec("list_rules", "查看已配置的策略方案、吧规词库与文本清洗规则", BrowseRead, json!({
            "type": "object", "properties": {}
        })),
        spec("list_loop_bans", "查看所有循环封禁任务及其运行状态", BrowseRead, json!({
            "type": "object",
            "properties": { "fid": { "type": "integer" } }
        })),
        spec("list_notification_channels", "查看提醒渠道与推送路由列表", BrowseRead, json!({
            "type": "object", "properties": {}
        })),
        spec("search_past_conversations", "在历史对话中检索用户以前聊过的贴吧、用户、规则或结论", BrowseRead, json!({
            "type": "object",
            "properties": {
                "query": { "type": "string", "description": "要回忆的关键词或主题" },
                "limit": { "type": "integer", "description": "最多返回的匹配片段数量（1-20，默认 8）" }
            },
            "required": ["query"]
        })),
        // LocalAnnotation (3)
        spec("set_user_note", "为指定用户设置本地备注别名、标签与说明", LocalAnnotation, json!({
            "type": "object",
            "properties": {
                "portrait": { "type": "string" },
                "alias": { "type": "string" },
                "tags": { "type": "array", "items": { "type": "string" } },
                "memo": { "type": "string" }
            },
            "required": ["portrait"]
        })),
        spec("toggle_whitelist", "将用户加入或移出本地白名单（免于自动巡检处置）", LocalAnnotation, json!({
            "type": "object",
            "properties": {
                "portrait": { "type": "string" },
                "is_whitelisted": { "type": "boolean" }
            },
            "required": ["portrait", "is_whitelisted"]
        })),
        spec("test_rule_preview", "将一段文本送入指定策略方案执行规则试跑预览", LocalAnnotation, json!({
            "type": "object",
            "properties": {
                "preset_id": { "type": "string" },
                "forum_name": { "type": "string" },
                "thread_title": { "type": "string" },
                "content": { "type": "string" },
                "run_model": { "type": "boolean" }
            },
            "required": ["content"]
        })),
        // ModerationWrite (7)
        spec("block_user", "在一个或多个管辖吧封禁指定用户（支持 1/3/10/30/90 天）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fids": { "type": "array", "items": { "type": "integer" } },
                "target": { "type": "string" },
                "day": { "type": "integer" },
                "reason": { "type": "string" }
            },
            "required": ["fids", "target", "day", "reason"]
        })),
        spec("unblock_user", "在指定管辖吧解封用户", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "target": { "type": "string", "description": "用户 portrait、UID 或昵称" },
                "portrait": { "type": "string" }
            },
            "required": ["fid", "target"]
        })),
        spec("create_batch_ban", "在管辖吧创建批量封禁任务（可选同步写入循环封禁队列）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "targets": { "type": "array", "items": { "type": "string" } },
                "day": { "type": "integer" },
                "reason": { "type": "string" },
                "also_add_loop_ban": { "type": "boolean", "description": "可选，是否在执行批量封禁的同时写入循环封禁队列" },
                "interval_hours": { "type": "integer", "description": "可选，续封间隔小时数（仅 also_add_loop_ban 为 true 时生效）" },
                "total_rounds": { "type": "integer", "description": "可选，循环次数；省略或 null 表示持续循封" }
            },
            "required": ["fid", "targets", "day", "reason"]
        })),
        spec("create_batch_loop_ban", "在管辖吧一次性批量封禁并加入循环封禁队列（合并生成单张操作确认卡，支持用户在确认卡上逐人勾选剔除误伤对象）", LoopBanWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer", "description": "执行封禁与循封的目标管辖吧编号 fid" },
                "day": { "type": "integer", "minimum": 1, "maximum": 90, "description": "每次封禁天数（1~90，默认 90）" },
                "interval_hours": { "type": "integer", "minimum": 1, "description": "可选，续封间隔小时数；省略时按天数自动推算（如 90 天为 2136 小时、1 天为 23 小时）确保到期前无缝续封" },
                "total_rounds": { "type": "integer", "minimum": 1, "description": "可选，循环次数；省略或 null 表示持续循封直至手动取消" },
                "also_block_now": { "type": "boolean", "description": "确认后是否立即执行首轮封禁（默认 true）" },
                "reason": { "type": "string", "description": "可选，统一封禁理由" },
                "targets": {
                    "type": "array",
                    "description": "目标用户数组（1~100 人），每项为 { target, nick_name?, evidence? } 对象（亦兼容纯字符串数组）",
                    "items": {
                        "type": "object",
                        "properties": {
                            "target": { "type": "string", "description": "用户 portrait、用户名或贴吧号" },
                            "nick_name": { "type": "string", "description": "可选，用户显示昵称" },
                            "evidence": { "type": "string", "description": "可选，简短立场判定依据摘录" }
                        },
                        "required": ["target"]
                    }
                }
            },
            "required": ["fid", "targets"]
        })),
        spec("delete_post", "删除指定楼层回复（仅删楼，如需封禁请单独调用封禁工具）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "tid": { "type": "integer" },
                "pid": { "type": "integer" },
                "reason": { "type": "string" }
            },
            "required": ["fid", "tid", "pid"]
        })),
        spec("delete_thread", "删除指定主题帖", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "tid": { "type": "integer" },
                "reason": { "type": "string" }
            },
            "required": ["fid", "tid"]
        })),
        spec("process_review_item", "审批巡检待复核队列中的条目（通过执行或忽略）", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "item_id": { "type": "string" },
                "decision": { "type": "string", "description": "approve 或 dismiss" }
            },
            "required": ["item_id", "decision"]
        })),
        spec("handle_appeal", "处理指定吧务封禁申诉", ModerationWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "appeal_ids": { "type": "array", "items": { "type": "integer" } },
                "refuse": { "type": "boolean" }
            },
            "required": ["fid", "appeal_ids"]
        })),
        // LoopBanWrite (4)
        spec("create_loop_ban", "创建循环封禁定时任务", LoopBanWrite, json!({
            "type": "object",
            "properties": {
                "fid": { "type": "integer" },
                "target": { "type": "string" },
                "day": { "type": "integer" },
                "interval_hours": { "type": "integer" },
                "reason": { "type": "string" },
                "total_rounds": { "type": "integer" }
            },
            "required": ["fid", "target", "day", "reason"]
        })),
        spec("pause_loop_ban", "暂停指定的循环封禁任务", LoopBanWrite, json!({
            "type": "object",
            "properties": { "id": { "type": "string" } },
            "required": ["id"]
        })),
        spec("resume_loop_ban", "恢复已暂停的循环封禁任务", LoopBanWrite, json!({
            "type": "object",
            "properties": { "id": { "type": "string" } },
            "required": ["id"]
        })),
        spec("delete_loop_ban", "删除指定的循环封禁任务", LoopBanWrite, json!({
            "type": "object",
            "properties": { "id": { "type": "string" } },
            "required": ["id"]
        })),
        // RuleManagement (7)
        spec("upsert_rule_preset", "新增或更新逛吧、兴趣雷达或自动巡检策略方案（传入 id 可更新已有方案，省略 id 则新建）", RuleManagement, json!({
            "type": "object",
            "properties": {
                "preset": {
                    "type": "object",
                    "description": "策略方案配置对象（字段与本地规则方案一致；新建时可只填必要字段，未填字段取默认演练模板）",
                    "properties": {
                        "id": { "type": "string", "description": "已有方案 ID；更新时传入，新建时省略" },
                        "name": { "type": "string", "description": "方案名称，例如「目标贴吧·广告引流巡检」" },
                        "description": { "type": "string", "description": "方案用途说明" },
                        "scope": {
                            "type": "string",
                            "enum": ["browse_control", "interest_radar", "forum_patrol"],
                            "description": "适用范围：browse_control（逛吧显示控制）、interest_radar（兴趣雷达）、forum_patrol（吧务自动巡检）"
                        },
                        "enabled": { "type": "boolean", "description": "是否启用" },
                        "dry_run": { "type": "boolean", "description": "演练模式开关：true 仅记录不实际删封，false 实际执行动作（建议先开启）" },
                        "forum_fids": {
                            "type": "array",
                            "items": { "type": "integer" },
                            "description": "绑定的贴吧编号 fid 列表；留空表示全局默认适用"
                        },
                        "quick_condition": {
                            "type": "object",
                            "description": "前置快速筛选条件",
                            "properties": {
                                "keywords": { "type": "array", "items": { "type": "string" }, "description": "命中关键词列表" },
                                "regex_patterns": { "type": "array", "items": { "type": "string" }, "description": "正则匹配规则列表" },
                                "min_author_level": { "type": ["integer", "null"], "description": "作者最低吧等级" },
                                "max_author_level": { "type": ["integer", "null"], "description": "作者最高吧等级（例如只查 <=3 级小号）" },
                                "ip_locations": { "type": "array", "items": { "type": "string" }, "description": "限定 IP 属地关键词列表" },
                                "user_tags": { "type": "array", "items": { "type": "string" }, "description": "限定本地用户标签列表" },
                                "content_types": {
                                    "type": "array",
                                    "items": { "type": "string", "enum": ["thread", "post", "comment"] },
                                    "description": "适用内容类型：thread 主题帖、post 回复楼层、comment 楼中楼"
                                },
                                "has_images": { "type": ["boolean", "null"], "description": "是否必须含图" },
                                "has_external_links": { "type": ["boolean", "null"], "description": "是否必须含外链" },
                                "min_thread_age_days": { "type": ["integer", "null"], "description": "主题帖发帖距今天数下限（防挖坟）" },
                                "min_inactive_days": { "type": ["integer", "null"], "description": "主题帖最后活跃距今天数下限（防挖坟）" },
                                "flood_max_replies": { "type": ["integer", "null"], "description": "连楼刷屏滑窗阈值" },
                                "flood_window_secs": { "type": ["integer", "null"], "description": "连楼刷屏滑动窗口秒数" },
                                "detect_qr_code": { "type": "boolean", "description": "是否开启本地二维码识别" },
                                "qr_content_patterns": { "type": "array", "items": { "type": "string" }, "description": "二维码解码内容匹配关键词" }
                            }
                        },
                        "use_ai_review": { "type": "boolean", "description": "命中前置条件后是否交由模型复核" },
                        "model_role": {
                            "type": "string",
                            "enum": ["fast", "deep", "vision"],
                            "description": "复核使用的模型角色：fast（快速筛查）、deep（深度复核）、vision（看图识别）"
                        },
                        "auto_execute_confidence": { "type": "number", "minimum": 0, "maximum": 1, "description": "自动执行置信度阈值（0~1，建议 >=0.9）" },
                        "review_confidence": { "type": "number", "minimum": 0, "maximum": 1, "description": "进入人工待审队列的置信度阈值（0~1）" },
                        "max_actions_per_10min": { "type": "integer", "minimum": 0, "description": "10 分钟内最多自动执行次数（0 表示不限）" },
                        "steps": {
                            "type": "array",
                            "description": "判定步骤列表（按 order 顺序拼接给模型）",
                            "items": {
                                "type": "object",
                                "properties": {
                                    "id": { "type": "string", "description": "步骤 ID" },
                                    "name": { "type": "string", "description": "步骤名称" },
                                    "role": { "type": "string", "enum": ["system", "user", "assistant"], "description": "消息角色" },
                                    "enabled": { "type": "boolean", "description": "是否启用" },
                                    "pinned_position": {
                                        "type": "string",
                                        "enum": ["top", "before_context", "after_context", "bottom"],
                                        "description": "插入位置"
                                    },
                                    "content": { "type": "string", "description": "步骤判定说明文案" },
                                    "order": { "type": "integer", "description": "排序权重，越小越靠前" }
                                },
                                "required": ["name", "content"]
                            }
                        },
                        "action": {
                            "type": "object",
                            "description": "命中后的展示或处置动作",
                            "properties": {
                                "display_mode": {
                                    "type": ["string", "null"],
                                    "enum": ["normal", "dimmed", "collapsed", "hidden", "highlighted", null],
                                    "description": "前台逛吧显示方式"
                                },
                                "badge_label": { "type": ["string", "null"], "description": "前台角标文字" },
                                "badge_tone": { "type": ["string", "null"], "description": "角标色调" },
                                "moderation_action": {
                                    "type": "string",
                                    "enum": ["none", "review", "delete", "delete_and_block", "block_only", "add_loop_ban"],
                                    "description": "吧务处置动作"
                                },
                                "block_days": { "type": ["integer", "null"], "description": "封禁天数（如 1 / 3 / 10 / 30 / 90）" },
                                "cascade_thread_if_op": { "type": "boolean", "description": "若为楼主是否连带删除主题帖" },
                                "reason_template": { "type": "string", "description": "封禁/审核理由模板" },
                                "notify_event": { "type": ["string", "null"], "description": "触发的提醒事件标识" }
                            }
                        }
                    },
                    "required": ["name"]
                }
            },
            "required": ["preset"]
        })),
        spec("delete_rule_preset", "删除指定策略方案", RuleManagement, json!({
            "type": "object",
            "properties": { "preset_id": { "type": "string" } },
            "required": ["preset_id"]
        })),
        spec("toggle_rule_preset", "启用或停用指定策略方案", RuleManagement, json!({
            "type": "object",
            "properties": {
                "preset_id": { "type": "string" },
                "enabled": { "type": "boolean" }
            },
            "required": ["preset_id", "enabled"]
        })),
        spec("upsert_lore_entry", "新增或更新吧规词库条目（传入 id 可更新已有词条，省略 id 则新建）", RuleManagement, json!({
            "type": "object",
            "properties": {
                "entry": {
                    "type": "object",
                    "description": "吧规词库条目内容（新建时只需提供 title 和 content，其余字段自动填充默认值）",
                    "properties": {
                        "id": { "type": "string", "description": "已有词条 ID；更新时传入，新建时省略" },
                        "title": { "type": "string", "description": "词条标题，例如「目标贴吧·禁引战规范」" },
                        "category": { "type": "string", "description": "分类名称，例如「吧规」「广告引流」「误伤豁免」" },
                        "enabled": { "type": "boolean", "description": "是否启用，默认 true" },
                        "always_active": { "type": "boolean", "description": "是否常驻生效（不依赖关键词触发），默认 false" },
                        "primary_keywords": { "type": "array", "items": { "type": "string" }, "description": "主触发关键词列表" },
                        "secondary_keywords": { "type": "array", "items": { "type": "string" }, "description": "辅助触发关键词列表" },
                        "secondary_logic": {
                            "type": "string",
                            "enum": ["and_any", "and_all", "not_any"],
                            "description": "辅助关键词逻辑：and_any（任一命中）、and_all（全部命中）、not_any（排除任一）"
                        },
                        "is_regex": { "type": "boolean", "description": "关键词是否按正则解释，默认 false" },
                        "priority": { "type": "integer", "description": "优先级数值，越大越优先挂载，默认 50" },
                        "content": { "type": "string", "description": "吧规细则、判定口径与反例说明" },
                        "shared_with_assistant": { "type": "boolean", "description": "是否同步提供给全局 AI 助手参考，默认 true" }
                    },
                    "required": ["title", "content"]
                }
            },
            "required": ["entry"]
        })),
        spec("delete_lore_entry", "删除指定吧规词库条目", RuleManagement, json!({
            "type": "object",
            "properties": { "entry_id": { "type": "string" } },
            "required": ["entry_id"]
        })),
        spec("upsert_text_cleaner", "新增或更新文本清洗规则（传入 id 可更新已有规则，省略 id 则新建）", RuleManagement, json!({
            "type": "object",
            "properties": {
                "cleaner": {
                    "type": "object",
                    "description": "文本清洗规则（新建时只需提供 name 和 pattern，其余字段自动填充默认值）",
                    "properties": {
                        "id": { "type": "string", "description": "已有规则 ID；更新时传入，新建时省略" },
                        "name": { "type": "string", "description": "清洗规则名称，例如「还原谐音微信联系方式」" },
                        "enabled": { "type": "boolean", "description": "是否启用，默认 true" },
                        "stage": {
                            "type": "string",
                            "enum": ["pre_match", "post_model"],
                            "description": "生效阶段：pre_match（匹配与送模前清洗，默认）、post_model（模型输出后清洗）"
                        },
                        "pattern": { "type": "string", "description": "要匹配的原文或正则表达式" },
                        "replacement": { "type": "string", "description": "替换后的文本（留空表示直接移除）" },
                        "is_regex": { "type": "boolean", "description": "pattern 是否为正则表达式，默认 false" },
                        "order": { "type": "integer", "description": "执行顺序，越小越先执行，默认 0" }
                    },
                    "required": ["name", "pattern"]
                }
            },
            "required": ["cleaner"]
        })),
        spec("delete_text_cleaner", "删除指定文本清洗规则", RuleManagement, json!({
            "type": "object",
            "properties": { "cleaner_id": { "type": "string" } },
            "required": ["cleaner_id"]
        })),
        // NotificationConfig (3)
        spec("upsert_notification_channel", "新增或更新提醒推送渠道配置", NotificationConfig, json!({
            "type": "object",
            "properties": { "channel": { "type": "object" } },
            "required": ["channel"]
        })),
        spec("upsert_notification_route", "新增或更新提醒推送路由规则", NotificationConfig, json!({
            "type": "object",
            "properties": { "route": { "type": "object" } },
            "required": ["route"]
        })),
        spec("test_notification_channel", "向指定提醒渠道发送一条测试消息", NotificationConfig, json!({
            "type": "object",
            "properties": { "channel_id": { "type": "string" } },
            "required": ["channel_id"]
        })),
        // EmbeddedBrowser (2)
        spec("open_embedded_url", "在内嵌网页中打开指定贴吧或参考链接", EmbeddedBrowser, json!({
            "type": "object",
            "properties": { "url": { "type": "string" } },
            "required": ["url"]
        })),
        spec("read_embedded_page_summary", "读取当前内嵌网页的正文摘要", EmbeddedBrowser, json!({
            "type": "object", "properties": {}
        })),
    ];
    tools.extend(tool_catalog_ext());
    tools
}

pub(super) fn spec(
    name: &str,
    description: &str,
    domain: AssistantPermissionDomain,
    parameters: Value,
) -> AssistantToolSpec {
    AssistantToolSpec {
        name: name.to_string(),
        description: description.to_string(),
        domain,
        parameters,
    }
}
