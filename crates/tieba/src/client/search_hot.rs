use super::*;

impl RealTiebaClient {
    pub(super) fn search_request(&self, query: &str, b: &str) -> Result<RequestBuilder> {
        let referer = url::Url::parse_with_params(
            &format!("{WEB}/mo/q/hybrid/search"),
            &[("keyword", query)],
        )
        .map_err(|_| TiebaError::Invalid("搜索词无效"))?;
        let mut req = self
            .http
            .get(format!("{WEB}/mo/q/search/user"))
            .query(&[("word", query)])
            .header("Referer", referer.as_str());
        if !b.is_empty() {
            req = req.header(COOKIE, token(b, None)?);
        }
        Ok(req)
    }

    /// 网页端搜帖原始响应（`fname` 为空时搜全站）。
    pub(super) async fn search_thread_rows(
        &self,
        query: &str,
        fname: Option<&str>,
        sort: ThreadSearchSort,
        p: u32,
        only_thread: bool,
        b: &str,
    ) -> Result<Value> {
        let (st, sm, sort_type) = search_thread_sort_params(sort);
        let mut params = form![
            "word" => query,
            "pn" => page(p)?,
            "st" => st,
            "sm" => sm,
            "sort_type" => sort_type,
            "only_thread" => u8::from(only_thread),
            "ie" => "utf-8"
        ];
        if let Some(name) = fname {
            params.push(("fname".into(), name.to_string()));
        }
        self.read_web("/mo/q/search/thread", &params, b).await
    }

    pub(super) async fn search_posts_impl(
        &self,
        word: &str,
        fname: Option<&str>,
        only_thread: bool,
        page_num: u32,
        rn: u32,
        bduss: Option<&str>,
    ) -> Result<ForumSearchPage> {
        let trimmed = word.trim();
        if trimmed.is_empty() {
            return Ok(ForumSearchPage {
                items: Vec::new(),
                page: page_num.max(1),
                has_more: false,
                total_num: 0,
            });
        }
        let clean_word: String = trimmed.chars().take(120).collect();
        let pn = page(page_num)?;
        let rn_clamped = if rn == 0 { 20 } else { rn.clamp(1, 50) };
        let clean_fname = fname.map(str::trim).filter(|s| !s.is_empty());
        let mut form = form![
            "word" => clean_word,
            "pn" => pn,
            "rn" => rn_clamped,
            "only_thread" => if only_thread { "1" } else { "0" },
            "sm" => "1",
            "_client_type" => "2",
            "_client_version" => ROUND9_CLIENT_VERSION,
        ];
        if let Some(kw) = clean_fname {
            form.push(("kw".into(), kw.to_string()));
        }
        if let Some(b) = bduss.filter(|s| !s.is_empty()) {
            token(b, None)?;
            form.push(("BDUSS".into(), b.to_string()));
        }
        let signed = sign_app(form);
        self.wait_read().await;
        let v = read_json(
            self.http
                .post(format!("{APP}/c/s/searchpost"))
                .form(&signed),
        )
        .await?;
        parse::search_posts(&v, page_num, rn_clamped, clean_fname)
    }

    pub(super) async fn get_personalized_feed_impl(
        &self,
        bduss: Option<&str>,
        load_type: u8,
        page_num: u32,
        rn: u32,
    ) -> Result<PersonalizedFeedPage> {
        let lt = if load_type == 2 { 2 } else { 1 };
        let pn = page(page_num)?;
        let rn_clamped = if rn == 0 { 15 } else { rn.clamp(1, 30) };
        let mut form = form![
            "_client_type" => "2",
            "_client_version" => ROUND9_CLIENT_VERSION,
            "load_type" => lt,
            "pn" => pn,
            "rn" => rn_clamped,
            "need_tags" => "0",
        ];
        if let Some(b) = bduss.filter(|s| !s.is_empty()) {
            token(b, None)?;
            form.push(("BDUSS".into(), b.to_string()));
        }
        let signed = sign_app(form);
        self.wait_read().await;
        let v = read_json(
            self.http
                .post(format!("{APP}/c/f/excellent/personalized"))
                .form(&signed),
        )
        .await?;
        for (tid, first_pid) in parse::extract_personalized_first_post_ids(&v) {
            self.put_cached_first_post_id(tid, first_pid);
        }
        parse::personalized_feed(&v, page_num.max(1))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn search_threads_impl(
        &self,
        query: &str,
        fid: Option<i64>,
        fname: Option<&str>,
        sort: ThreadSearchSort,
        p: u32,
        only_thread: bool,
        b: &str,
    ) -> Result<Page<ThreadSearchResultItem>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Page {
                items: Vec::new(),
                has_more: false,
            });
        }
        let resolved_name = match fname.map(str::trim).filter(|s| !s.is_empty()) {
            Some(name) => Some(name.to_string()),
            None => match fid.filter(|id| *id > 0) {
                Some(id) => self.forum_name(id).await.ok(),
                None => None,
            },
        };
        let v = self
            .search_thread_rows(q, resolved_name.as_deref(), sort, p, only_thread, b)
            .await?;
        let mut items = parse::thread_search_results(&v, fid, resolved_name.as_deref());
        if sort == ThreadSearchSort::ReplyDesc {
            // 官方没有按回复数排序的选项，在相关度结果的当前页内排序
            items.sort_by_key(|t| std::cmp::Reverse(t.reply_num));
        }
        let has_more = num(&v["data"]["has_more"]) != 0;
        Ok(Page { items, has_more })
    }

    pub(super) async fn get_hot_topics_impl(&self, bduss: Option<&str>) -> Result<Vec<HotTopicItem>> {
        let primary = self
            .read_web(
                "/hottopic/browse/topicList",
                &Form::new(),
                bduss.unwrap_or_default(),
            )
            .await
            .map(|v| parse::hot_topics(&v));
        if let Ok(items) = &primary
            && !items.is_empty()
        {
            return primary;
        }
        let fallback = self
            .read_app_optional_v(
                "/c/f/excellent/topicList",
                form!["pn" => 1, "rn" => 30],
                bduss,
                ROUND9_CLIENT_VERSION,
            )
            .await
            .map(|v| parse::hot_topics(&v))
            .unwrap_or_default();
        if fallback.is_empty() { primary } else { Ok(fallback) }
    }

    pub(super) async fn get_hot_topic_detail_impl(
        &self,
        topic_name: &str,
        topic_id: Option<i64>,
        page_num: u32,
        bduss: Option<&str>,
    ) -> Result<HotTopicDetail> {
        page(page_num)?;
        let asked: String = topic_name.trim().chars().take(120).collect();
        let topic_id = topic_id.filter(|id| *id > 0);
        if asked.is_empty() && topic_id.is_none() {
            return Err(TiebaError::Invalid("请选择要查看的热点话题"));
        }
        let b = bduss.unwrap_or_default();
        // `/hottopic/browse/topicDetail` 已跳转到错误页、`/c/f/excellent/topicDetail` 返回空正文，
        // 目前可用的是话题页自身使用的 `newtopic/topicDetail`（仅支持首页，不带页码）。
        // 当上游 `relate_thread.thread_list` 为空时，不再盲目回退全站搜索，避免混入无关广告帖。
        let mut query = Form::new();
        if let Some(id) = topic_id {
            query.push(("topic_id".into(), id.to_string()));
        }
        if !asked.is_empty() {
            query.push(("topic_name".into(), asked.clone()));
        }
        let parts = self
            .read_web("/mo/q/newtopic/topicDetail", &query, b)
            .await
            .map(|v| parse::hot_topic_parts(&v))?;
        let topic = parts.topic.unwrap_or_else(|| HotTopicItem {
            topic_id: topic_id.unwrap_or(0),
            topic_name: asked,
            ..Default::default()
        });
        let (mut threads, has_more) = if page_num == 1 {
            (parts.threads, parts.has_more)
        } else {
            (Vec::new(), false)
        };
        let mut seen = HashSet::new();
        threads.retain(|t| seen.insert(t.tid));
        let mut related_forums = parts.related_forums;
        if related_forums.is_empty() && page_num == 1 && !topic.topic_name.is_empty() {
            related_forums = self
                .search_forums(&topic.topic_name, bduss)
                .await
                .unwrap_or_default();
        }
        Ok(HotTopicDetail {
            topic,
            threads,
            related_forums,
            has_more,
        })
    }

    pub(super) async fn search_forums_impl(
        &self,
        query: &str,
        bduss: Option<&str>,
    ) -> Result<Vec<ForumSearchItem>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(Vec::new());
        }
        let clean_q: String = q.chars().take(60).collect();
        self.wait_read().await;
        let req1 = self
            .http
            .get(format!("{WEB}/mo/q/search/forum"))
            .query(&[("word", clean_q.as_str())])
            .header("Referer", format!("{WEB}/"));
        let req1 = if let Some(b) = bduss.filter(|s| !s.trim().is_empty()) {
            req1.header("Cookie", format!("BDUSS={}", b.trim()))
        } else {
            req1
        };
        if let Ok(res) = send(req1).await
            && let Ok(raw) = bytes(res).await
            && let Ok(v) = serde_json::from_slice::<Value>(&raw)
        {
            let items = dossier::forum_search_results(&v);
            if !items.is_empty() {
                return Ok(items);
            }
        }
        // 回退到 /suggestion 接口
        self.wait_read().await;
        let req2 = self
            .http
            .get(format!("{WEB}/suggestion"))
            .query(&[("query", clean_q.as_str()), ("ie", "utf-8")])
            .header("Referer", format!("{WEB}/"));
        let req2 = if let Some(b) = bduss.filter(|s| !s.trim().is_empty()) {
            req2.header("Cookie", format!("BDUSS={}", b.trim()))
        } else {
            req2
        };
        let raw2 = bytes(send(req2).await?).await?;
        let v2: Value = serde_json::from_slice(&raw2)
            .map_err(|_| TiebaError::Protocol("搜吧响应"))?;
        Ok(dossier::forum_search_results(&v2))
    }
}
