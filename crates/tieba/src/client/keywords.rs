use super::*;

pub(super) fn build_keyword_commit_form(
    fid: i64,
    deal_type: i32,
    call_from: i32,
    items: &[KeywordCommitItem],
    del_reason: Option<&str>,
) -> Result<Form> {
    if fid <= 0 {
        return Err(TiebaError::Invalid("无效的吧 ID"));
    }
    if items.is_empty() {
        return Err(TiebaError::Invalid("请选择要处理的识别结果"));
    }
    if !matches!(deal_type, 1..=3) {
        return Err(TiebaError::Invalid("无效的处理动作类型"));
    }
    let payload: Vec<serde_json::Value> = items
        .iter()
        .map(|it| {
            serde_json::json!({
                "type": it.item_type,
                "thread_id": it.thread_id,
                "post_id": it.post_id,
                "sub_post_id": it.sub_post_id,
                "keywords": it.keywords,
            })
        })
        .collect();
    let deal_info = serde_json::to_string(&payload)
        .map_err(|_| TiebaError::Invalid("识别结果参数序列化失败"))?;
    let mut params = form![
        "forum_id" => fid,
        "deal_type" => deal_type,
        "call_from" => if call_from == 2 { 2 } else { 1 },
        "deal_info" => deal_info,
    ];
    if let Some(reason) = del_reason.map(str::trim).filter(|s| !s.is_empty()) {
        params.push(("bawu_del_reason_info".into(), reason.to_string()));
    }
    Ok(params)
}


pub(super) fn normalize_keyword_history_days(time_days: Option<u32>) -> u32 {
    time_days
        .filter(|d| matches!(d, 3 | 7 | 30 | 90 | 180 | 365))
        .unwrap_or(7)
}

pub(super) fn build_keyword_results_query(
    fid: i64,
    pn: u32,
    rn: u32,
    item_type: i32,
    keywords: &[String],
    history: bool,
    time_days: Option<u32>,
) -> Vec<(String, String)> {
    let effective_type = if history && !(0..=1).contains(&item_type) {
        0
    } else {
        item_type
    };
    let mut query = form![
        "forum_id" => fid,
        "pn" => pn,
        "rn" => rn,
        "type" => effective_type,
    ];
    if history {
        query.push((
            "time".into(),
            normalize_keyword_history_days(time_days).to_string(),
        ));
    }
    let mut seen = std::collections::HashSet::new();
    for kw in keywords
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && *s != "不选择")
    {
        if seen.insert(kw) {
            query.push(("keywords[]".into(), kw.to_string()));
        }
    }
    query
}

impl RealTiebaClient {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn list_keyword_results_impl(
        &self,
        fid: i64,
        page: u32,
        rn: u32,
        item_type: i32,
        keywords: &[String],
        history: bool,
        time_days: Option<u32>,
        auth_bduss: &str,
        auth_stoken: Option<&str>,
    ) -> Result<KeywordIdentifyPage> {
        if fid <= 0 {
            return Err(TiebaError::Invalid("无效的吧 ID"));
        }
        let pn = page.max(1);
        let rn = rn.clamp(1, 50);
        let clean_keywords: Vec<String> = keywords
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && *s != "不选择")
            .map(ToOwned::to_owned)
            .collect();
        // 百度 getKeywordsHistoryList 传空 keywords[] 必返 110003，直接在本地短路返回空页。
        if history && clean_keywords.is_empty() {
            return Ok(KeywordIdentifyPage {
                items: Vec::new(),
                has_more: false,
                total: 0,
                page: pn,
                tbs: None,
            });
        }
        let path = if history {
            "/mo/q/bawu/getKeywordsHistoryList"
        } else {
            "/mo/q/bawu/getKeywordsResultList"
        };
        let query = build_keyword_results_query(
            fid,
            pn,
            rn,
            item_type,
            &clean_keywords,
            history,
            time_days,
        );
        self.wait_read().await;
        let req = self.http.get(format!("{WEB}{path}")).query(&query);
        let v = json(self.web(req, auth_bduss, auth_stoken)?).await?;
        parse::keyword_identify_page(&v, pn)
    }

    pub(super) async fn get_keyword_auto_config_impl(
        &self,
        fid: i64,
        auth_bduss: &str,
        auth_stoken: Option<&str>,
    ) -> Result<KeywordAutoConfig> {
        if fid <= 0 {
            return Err(TiebaError::Invalid("无效的吧 ID"));
        }
        let query = form![
            "forum_id" => fid,
            "need_low_keywords" => 1,
        ];
        self.wait_read().await;
        let req = self
            .http
            .get(format!("{WEB}/mo/q/bawu/autoManagementInfo"))
            .query(&query);
        let v = json(self.web(req, auth_bduss, auth_stoken)?).await?;
        parse::keyword_auto_config(&v)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn commit_keyword_results_impl(
        &self,
        fid: i64,
        deal_type: i32,
        call_from: i32,
        items: &[KeywordCommitItem],
        del_reason: Option<&str>,
        auth_bduss: &str,
        auth_stoken: Option<&str>,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        let params = build_keyword_commit_form(fid, deal_type, call_from, items, del_reason)?;
        self.web_form("bawu/commitKeywordsResult", auth_bduss, auth_stoken, params)
            .await?;
        Ok(())
    }
}
