# 贴吧 Prime：用户搜索与多源「足迹与分布」规约

> 基于 `HuanCheng65/TiebaLite` (`4.0-dev`)、`makise2060/FluxTie` (`main`) 与 `lumina37/aiotieba` (`master`) 的源码参考与实际接口测试整理。界面文案避免展示内部技术术语。

## 1. 统一搜索用户
- 入口：`GET /api/users/search?query=...` 与 `GET /api/users/resolve?query=...`：
  - **昵称搜索**：`GET https://tieba.baidu.com/mo/q/search/user?word=...`（返回 `exactMatch` 与 `fuzzyMatch[]`），必要时配合 `/c/s/searchpost` 收集候选。
  - **`tieba_uid` 查询**：`POST https://tiebac.baidu.com/c/u/user/getUserByTiebaUid`（`cmd=309702`）。
  - **`portrait` / `user_name` 反查**：`GET https://tieba.baidu.com/home/get/panel?id=...` 或 `?un=...`。
  - **本地曾用名库命中**：按 `portrait` 主键记录历史见过的 `nick_name`（表 `user_alias_history`），改名后仍可通过本地曾用名检索。

## 2. 四层多源信息聚合（`GET /api/users/{portrait}/dossier` & `POST /api/users/{portrait}/probe-forums`）
1. **公开主页画像 (`profile`)**：提取 `ip_address`、`tb_age`、`post_num`、`thread_num`、`fans_num`、`concern_num`、`my_like_num`（部分账号隐藏关注列表时仍会返回关注总数）、`bawu_badges`、`god_badges`、`privSets`（公开/好友/隐藏标记）及封禁状态。
2. **历史发言补充通道**：
   - 主通道：`/c/u/feed/userpost`。
   - 兜底通道：遇到隐藏或空列表时尝试低版本 `_client_version` 参数请求，返回记录标注 `source = "legacy_history_fallback"`。
   - 吧内/全站检索补充：按需通过 `/c/s/searchpost` 与 `/mo/q/search/thread` 补充公开楼层轨迹，字段中标记 `used_search_fallback` / `search_fallback_count`（已废弃或 403 的 `/f/search/ures` 不再调用）。
3. **定向贴吧等级查询**：
   - `POST https://tiebac.baidu.com/c/f/forum/getUserForumLevelInfo`（`forum_id` + `friend_portrait`）。
   - 对候选吧集合（管辖吧、当前浏览吧、历史发言出现的吧及用户手动输入的贴吧）以受控并发查询 `is_follow`、`level_id`、`level_name`、`sign_days`、`thread_num` 与 `role_name`，在前端标注为「定向检测」。
4. **本地被动归档与管辖吧吧务日志**：
   - 浏览帖子或运行巡检时沉淀 `user_post_archive` 与 `user_alias_history`。
   - 对管辖吧合并 `listUserLog` / `listPostLog` 中的删封记录。
   - 若目标隐藏主页、删帖或注销，仍可展示先前已写入本地留档的记录（标注「本地留档」），覆盖范围取决于实际采集与本地保留策略。

领域枚举 `FootprintSource`（`crates/domain/src/dossier.rs`）当前包含：`PublicFollow`、`ProbedLevel`、`HistoryInferred`、`LocalArchive`、`BawuLog`。

## 3. 用户档案抽屉界面
用户个人档案抽屉包含 3 个页签：**「足迹与分布」**、**「发言记录」**、**「管理 / 封禁」**（有管辖吧时高亮可用）：
1. **活跃贴吧分布图（SVG 条形图 + 占比环图）**：展示高频贴吧、等级徽章、发言数及来源标签（`公开关注` / `定向检测` / `历史检索` / `本地留档`），点击贴吧可筛选下方记录。
2. **活跃热力图（近 12 周日历热力格 + 24 小时作息分布条）**：辅助观察发帖集中时段、活跃度变化与账号活跃历史。
3. **定向检测指定贴吧等级**：目标隐藏关注列表时显示「检测指定贴吧」快捷栏，可查询已绑定的管辖吧/常逛吧或输入任意贴吧名。
4. **多维筛选时间轴**：按贴吧、关键词、主帖/回复、数据来源筛选，支持跳转原帖楼层及触发「请 AI 助手总结活动特征」。

## 4. 限制说明
- 上游贴吧接口可能受频率限制、登录态要求、隐私设置或百度侧字段变更影响，多源聚合结果为尽力获取，不保证完整性。
- 涉及「曾用名」「历史分布」与「活动时段」的统计仅反映已采样到的公开信息与本地留档数据，不等同于账号完整历史。
