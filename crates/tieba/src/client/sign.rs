use super::*;

impl RealTiebaClient {
    pub(super) async fn get_forum_list_for_sign_impl(&self, bduss: &str) -> Result<SignForumListSnapshot> {
        let v = self
            .read_app_v(
                "/c/f/forum/getforumlist",
                form!["like_forum"=>1, "recommend"=>0, "topic"=>0],
                bduss,
                ROUND9_CLIENT_VERSION,
            )
            .await?;
        parse::sign_forum_list(&v)
    }

    pub(super) async fn msign_forums_impl(
        &self,
        fids: &[i64],
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<Vec<tieba_prime_domain::sign::SignForumOutcome>> {
        // 真号测试安全围栏：逐个校验每个传入 fid 及双白名单，任意越界立即拒绝且绝不发送上游请求。
        for &fid in fids {
            self.guard.check_scope(fid)?;
        }
        let mut seen = HashSet::new();
        let unique_fids: Vec<i64> = fids
            .iter()
            .copied()
            .filter(|&fid| fid > 0 && seen.insert(fid))
            .collect();
        if unique_fids.is_empty() {
            return Ok(Vec::new());
        }
        token(bduss, stoken)?;
        let mut all_outcomes = Vec::with_capacity(unique_fids.len());
        for chunk in unique_fids.chunks(50) {
            self.interactions.until_ready().await;
            let joined = chunk
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(",");
            let v = self
                .with_tbs_retry(bduss, stoken, |tbs| {
                    let joined = joined.clone();
                    async move {
                        let form = app_form_with_version(
                            form!["forum_ids"=>joined, "tbs"=>tbs],
                            bduss,
                            ROUND9_CLIENT_VERSION,
                        )?;
                        read_json(
                            self.http
                                .post(format!("{APP}/c/c/forum/msign"))
                                .form(&form),
                        )
                        .await
                    }
                })
                .await?;
            all_outcomes.extend(parse::msign_outcomes(&v, chunk)?);
        }
        Ok(all_outcomes)
    }

    pub(super) async fn get_forum_meta_fallback_impl(
        &self,
        fname: &str,
        bduss: Option<&str>,
    ) -> Result<Option<(i64, i64, i64, Vec<ForumNavTab>)>> {
        let kw = fname.trim();
        if kw.is_empty() {
            return Ok(None);
        }
        let url = url::Url::parse_with_params(
            &format!("{WEB}/mg/f/getFrsData"),
            &[
                ("kw", kw),
                ("rn", "5"),
                ("pn", "1"),
                ("is_good", "0"),
                ("cid", "0"),
                ("sort_type", "0"),
                ("only_thread_list", "0"),
                ("obj_param2", "chrome"),
            ],
        )
        .map_err(|_| TiebaError::Invalid("贴吧名称无效"))?;
        let mut req = self
            .http
            .get(url)
            .header(reqwest::header::USER_AGENT, PM_MOBILE_UA)
            .header(reqwest::header::REFERER, "https://tieba.baidu.com/");
        if let Some(b) = bduss.filter(|s| !s.is_empty()) {
            req = req.header(COOKIE, token(b, None)?);
        }
        self.wait_read().await;
        match read_json(req).await {
            Ok(v) => Ok(parse::forum_meta_fallback(&v)),
            Err(_) => Ok(None),
        }
    }

    pub(super) async fn sign_forum_impl(
        &self,
        fid: i64,
        fname: &str,
        b: &str,
        s: Option<&str>,
    ) -> Result<SignForumOutcome> {
        self.guard.check_scope(fid)?;
        let clean_name = if fname.trim().is_empty() {
            self.forum_name(fid).await?
        } else {
            fname.trim().to_string()
        };
        if fid <= 0 || clean_name.is_empty() {
            return Err(TiebaError::Invalid("贴吧信息无效"));
        }
        self.interactions.until_ready().await;
        let outcome = self
            .with_tbs_retry(b, s, |tbs| {
                let clean_name = clean_name.clone();
                async move {
                    let form = app_form(form!["fid"=>fid,"kw"=>clean_name,"tbs"=>tbs.clone()], b)?;
                    let res = send(self.http.post(format!("{APP}/c/c/forum/sign")).form(&form)).await?;
                    let body = bytes(res).await?;
                    let v: Value = serde_json::from_slice(&body)
                        .map_err(|_| TiebaError::Protocol("签到响应"))?;
                    let code = string(&v["error_code"]).parse::<i64>().unwrap_or(-1);
                    let err_msg = extract_write_error_msg(&v);
                    if code != 0
                        && is_stale_tbs_error(&TiebaError::remote_msg(
                            code,
                            if err_msg.contains("tbs") {
                                "tbs expired"
                            } else {
                                "签到参数已过期"
                            },
                        ))
                        && (err_msg.to_ascii_lowercase().contains("tbs")
                            || err_msg.contains("参数已过期")
                            || err_msg.contains("页面已过期")
                            || err_msg.contains("会话已过期")
                            || err_msg.contains("令牌已过期"))
                    {
                        return Err(TiebaError::remote_msg(code, "tbs已过期"));
                    }
                    Ok((v, code, tbs))
                }
            })
            .await?;
        let (v, code, tbs) = outcome;
        match code {
            0 => {
                let ui = &v["user_info"];
                Ok(SignForumOutcome {
                    status: SignForumStatus::Success,
                    exp_gain: num(&ui["sign_bonus_point"]),
                    continuous_days: num(&ui["cont_sign_num"]),
                    rank: num(&ui["user_sign_rank"]),
                    message: "签到成功".to_string(),
                })
            }
            160002 => Ok(SignForumOutcome {
                status: SignForumStatus::AlreadySigned,
                exp_gain: 0,
                continuous_days: 0,
                rank: 0,
                message: "今日已签到".to_string(),
            }),
            2150040 | 340006 | 40 | 429 | 220001 => Ok(SignForumOutcome {
                status: SignForumStatus::RiskControl,
                exp_gain: 0,
                continuous_days: 0,
                rank: 0,
                message: "贴吧提示需要完成安全验证，已暂停自动签到".to_string(),
            }),
            1 | 401 | 110001 | 110002 => Ok(SignForumOutcome {
                status: SignForumStatus::AuthExpired,
                exp_gain: 0,
                continuous_days: 0,
                rank: 0,
                message: "登录状态已失效，请重新登录".to_string(),
            }),
            _ => {
                let web_req = self
                    .web(self.http.post(format!("{WEB}/sign/add")), b, s)?
                    .form(&form!["ie"=>"utf-8","kw"=>clean_name,"tbs"=>tbs]);
                match send(web_req).await {
                    Ok(wres) => {
                        let wbody = bytes(wres).await?;
                        let wv: Value = serde_json::from_slice(&wbody)
                            .map_err(|_| TiebaError::Protocol("签到响应"))?;
                        let no = string(&wv["no"]).parse::<i64>().unwrap_or(-1);
                        match no {
                            0 => Ok(SignForumOutcome {
                                status: SignForumStatus::Success,
                                exp_gain: num(&wv["data"]["uinfo"]["sign_bonus_point"]),
                                continuous_days: num(&wv["data"]["uinfo"]["cont_sign_num"]),
                                rank: num(&wv["data"]["uinfo"]["user_sign_rank"]),
                                message: "签到成功".to_string(),
                            }),
                            1101 | 1102 => Ok(SignForumOutcome {
                                status: SignForumStatus::AlreadySigned,
                                exp_gain: 0,
                                continuous_days: 0,
                                rank: 0,
                                message: "今日已签到".to_string(),
                            }),
                            2150040 | 340006 | 40 | 429 => Ok(SignForumOutcome {
                                status: SignForumStatus::RiskControl,
                                exp_gain: 0,
                                continuous_days: 0,
                                rank: 0,
                                message: "贴吧提示需要完成安全验证，已暂停自动签到".to_string(),
                            }),
                            1 | 401 | 110001 | 110002 => Ok(SignForumOutcome {
                                status: SignForumStatus::AuthExpired,
                                exp_gain: 0,
                                continuous_days: 0,
                                rank: 0,
                                message: "登录状态已失效，请重新登录".to_string(),
                            }),
                            _ => Ok(SignForumOutcome {
                                status: SignForumStatus::Failed,
                                exp_gain: 0,
                                continuous_days: 0,
                                rank: 0,
                                message: format!("签到未能完成（错误码 {no}）"),
                            }),
                        }
                    }
                    Err(e) if e.is_auth_expired() => Ok(SignForumOutcome {
                        status: SignForumStatus::AuthExpired,
                        exp_gain: 0,
                        continuous_days: 0,
                        rank: 0,
                        message: "登录状态已失效，请重新登录".to_string(),
                    }),
                    Err(e) if e.is_rate_limited_or_risk() => Ok(SignForumOutcome {
                        status: SignForumStatus::RiskControl,
                        exp_gain: 0,
                        continuous_days: 0,
                        rank: 0,
                        message: "操作过于频繁或触发验证，已暂停".to_string(),
                    }),
                    Err(_) => Ok(SignForumOutcome {
                        status: SignForumStatus::Failed,
                        exp_gain: 0,
                        continuous_days: 0,
                        rank: 0,
                        message: format!("签到未能完成（错误码 {code}）"),
                    }),
                }
            }
        }
    }

    pub(super) async fn unfollow_forum_impl(
        &self,
        b: &str,
        s: Option<&str>,
        fid: i64,
        fname: &str,
    ) -> Result<()> {
        self.guard.check_scope(fid)?;
        let clean_name = if fname.trim().is_empty() {
            self.forum_name(fid).await?
        } else {
            fname.trim().to_string()
        };
        self.interactions.until_ready().await;
        self.with_tbs_retry(b, s, |tbs| {
            let clean_name = clean_name.clone();
            async move {
                let form = app_form(form!["fid"=>fid,"kw"=>clean_name,"tbs"=>tbs], b)?;
                json(
                    self.http
                        .post(format!("{APP}/c/c/forum/unfavolike"))
                        .form(&form),
                )
                .await
            }
        })
        .await?;
        Ok(())
    }

    pub(super) async fn set_forum_follow_impl(
        &self,
        fid: i64,
        fname: &str,
        follow: bool,
        bduss: &str,
        stoken: Option<&str>,
    ) -> Result<ForumFollowResult> {
        self.guard.check_scope(fid)?;
        if fid <= 0 {
            return Err(TiebaError::Invalid("贴吧编号无效"));
        }
        let clean_name = if fname.trim().is_empty() {
            self.forum_name(fid).await?
        } else {
            fname.trim().trim_end_matches('吧').trim().to_string()
        };
        if clean_name.is_empty() {
            return Err(TiebaError::Invalid("贴吧名称无效"));
        }
        self.interactions.until_ready().await;
        let endpoint = if follow {
            format!("{APP}/c/c/forum/like")
        } else {
            format!("{APP}/c/c/forum/unfavolike")
        };
        let idempotent_followed = self
            .with_tbs_retry(bduss, stoken, |tbs| {
                let clean_name = clean_name.clone();
                let endpoint = endpoint.clone();
                async move {
                    let form = app_form(
                        form!["fid" => fid, "kw" => clean_name, "tbs" => tbs],
                        bduss,
                    )?;
                    let raw = bytes(send(self.http.post(endpoint).form(&form)).await?).await?;
                    let v: Value = serde_json::from_slice(&raw)
                        .map_err(|_| TiebaError::Protocol("关注操作响应"))?;
                    let code = extract_write_error_code(&v)
                        .ok_or(TiebaError::Protocol("关注操作响应状态码"))?;
                    if code != 0 {
                        // 160002 = 已经关注该贴吧；视为幂等成功
                        if follow && code == 160002 {
                            return Ok(true);
                        }
                        let err_msg = extract_write_error_msg(&v);
                        let fallback = if follow {
                            "关注贴吧失败，请稍后重试"
                        } else {
                            "取消关注失败，请稍后重试"
                        };
                        let msg = write_error_message_from_msg(&err_msg, fallback);
                        return Err(TiebaError::remote_msg(code, msg));
                    }
                    Ok(false)
                }
            })
            .await?;
        if idempotent_followed {
            return Ok(ForumFollowResult {
                fid,
                fname: clean_name,
                followed: true,
                message: "已关注该贴吧".to_string(),
            });
        }
        Ok(ForumFollowResult {
            fid,
            fname: clean_name,
            followed: follow,
            message: if follow {
                "关注成功".to_string()
            } else {
                "已取消关注".to_string()
            },
        })
    }
}
