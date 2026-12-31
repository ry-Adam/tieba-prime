use super::*;

#[derive(Debug, Clone)]
pub(crate) struct OfficialGroupMeta {
    pub group_id: i64,
    pub group_type: i32,
    pub last_msg_id: i64,
}

#[derive(Debug, Clone)]
pub(crate) struct HandshakeInfo {
    pub self_uid: i64,
    pub priv_group_id: i64,
    pub priv_last_msg_id: i64,
    pub official_groups: Vec<OfficialGroupMeta>,
}

pub(super) struct ImSession {
    pub(super) ws: WsStream,
    pub(super) aes_key: [u8; WS_AES_KEY_LEN],
    pub(super) next_req_id: u32,
    pub(super) handshake: HandshakeInfo,
}

impl ImSession {
    async fn connect(
        url: &str,
        bduss: &str,
        stoken: Option<&str>,
        encrypt_sec_key: bool,
    ) -> Result<Self, ImError> {
        ensure_rustls_provider();
        let mut req = url
            .into_client_request()
            .map_err(|_| ImError::Transport("私信通道地址无效".into()))?;
        let headers = req.headers_mut();
        headers.insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_static(IM_SUBPROTOCOL_HEADER),
        );
        headers.insert(
            "Sec-WebSocket-Extensions",
            HeaderValue::from_static(IM_EXTENSION_HEADER),
        );
        headers.insert("Accept-Encoding", HeaderValue::from_static("gzip"));
        headers.insert("User-Agent", HeaderValue::from_static(IM_USER_AGENT));

        let (ws, _) = tokio::time::timeout(CONNECT_TIMEOUT, connect_async(req))
            .await
            .map_err(|_| {
                tracing::debug!(url, "native IM websocket connect timed out");
                ImError::Transport("连接私信服务超时".into())
            })?
            .map_err(|err| {
                tracing::debug!(
                    url,
                    error = %err,
                    "native IM websocket handshake/connect failed"
                );
                ImError::Transport("暂时无法连接私信服务".into())
            })?;

        let mut ws_sec_key = [0u8; WS_SEC_KEY_LEN];
        rand::thread_rng().fill_bytes(&mut ws_sec_key);
        let aes_key = derive_aes_key(&ws_sec_key);
        let secret_key = if encrypt_sec_key {
            rsa_encrypt_sec_key(&ws_sec_key)?
        } else {
            ws_sec_key.to_vec()
        };

        let mut session = Self {
            ws,
            aes_key,
            next_req_id: 1,
            handshake: HandshakeInfo {
                self_uid: 0,
                priv_group_id: 0,
                priv_last_msg_id: 0,
                official_groups: Vec::new(),
            },
        };
        let body = encode_update_client_info(bduss, stoken, secret_key);
        let resp = session
            .call(CMD_UPDATE_CLIENT_INFO, &body, false, false)
            .await?;
        session.handshake = parse_update_client_info(&resp)?;
        Ok(session)
    }

    async fn call(
        &mut self,
        cmd: u32,
        payload: &[u8],
        encrypt: bool,
        compress: bool,
    ) -> Result<Vec<u8>, ImError> {
        let req_id = self.next_req_id;
        self.next_req_id = self.next_req_id.wrapping_add(1).max(1);
        let key = encrypt.then_some(&self.aes_key);
        let frame = pack_frame(cmd, req_id, payload, key, compress)?;

        tokio::time::timeout(IO_TIMEOUT, self.ws.send(WsMessage::Binary(frame.into())))
            .await
            .map_err(|_| ImError::Transport("发送私信请求超时".into()))?
            .map_err(|_| ImError::Transport("私信连接已中断".into()))?;

        tokio::time::timeout(IO_TIMEOUT, async {
            let mut skipped = 0usize;
            while let Some(msg_res) = self.ws.next().await {
                let msg = msg_res.map_err(|_| ImError::Transport("读取私信响应失败".into()))?;
                match msg {
                    WsMessage::Binary(bytes) => {
                        let (resp_cmd, resp_id, resp_body) =
                            unpack_frame(&bytes, Some(&self.aes_key))?;
                        if resp_cmd == cmd && resp_id == req_id {
                            return Ok(resp_body);
                        }
                        skipped += 1;
                        if skipped >= MAX_SKIPPED_FRAMES {
                            return Err(ImError::Transport("私信服务响应异常".into()));
                        }
                    }
                    WsMessage::Ping(payload) => {
                        let _ = self.ws.send(WsMessage::Pong(payload)).await;
                    }
                    WsMessage::Close(_) => {
                        return Err(ImError::Transport("私信连接已关闭".into()));
                    }
                    _ => {}
                }
            }
            Err(ImError::Transport("私信连接已断开".into()))
        })
        .await
        .map_err(|_| ImError::Transport("等待私信响应超时".into()))?
    }

    async fn close(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(1), self.ws.close(None)).await;
    }
}

pub(super) fn next_record_id(last_msg_id: i64) -> i64 {
    if last_msg_id > 0 {
        if let Some(scaled) = last_msg_id.checked_mul(100).and_then(|v| v.checked_add(1)) {
            return scaled;
        }
        if last_msg_id < i64::MAX {
            return last_msg_id + 1;
        }
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(1)
        .max(1)
}

/// 通过贴吧 App 原生通道拉取官方通知（吧主通知 / 吧广播 / 站务消息 / 系统消息）。
pub(crate) async fn fetch_official_notices(
    bduss: &str,
    stoken: Option<&str>,
) -> Result<Vec<OfficialNoticeItem>, ImError> {
    fetch_official_notices_at(DEFAULT_IM_WS_URL, bduss, stoken, true).await
}

pub(crate) async fn fetch_official_notices_at(
    url: &str,
    bduss: &str,
    stoken: Option<&str>,
    encrypt_sec_key: bool,
) -> Result<Vec<OfficialNoticeItem>, ImError> {
    let mut session = ImSession::connect(url, bduss, stoken, encrypt_sec_key).await?;
    let groups = session.handshake.official_groups.clone();
    if groups.is_empty() {
        session.close().await;
        return Ok(Vec::new());
    }
    let group_meta: HashMap<i64, OfficialGroupMeta> =
        groups.iter().map(|g| (g.group_id, g.clone())).collect();
    // 贴吧 IM 消息 ID 为非连续雪花大整数（相邻消息跨度常达数千万），
    // `last_msg_id = 0` 会返回空列表，而 `last_msg_id = 1` 可在单次请求内拉取该分组最新一页（约 30 条）消息。
    let req_pairs: Vec<(i64, i64)> = groups
        .iter()
        .map(|g| (g.group_id, if g.last_msg_id > 1 { 1 } else { 0 }))
        .collect();
    let body = encode_get_group_msgs(&req_pairs, 1);
    let raw = match session.call(CMD_GET_GROUP_MSG, &body, true, true).await {
        Ok(raw) => raw,
        Err(err) => {
            session.close().await;
            return Err(err);
        }
    };
    let mut items = parse_official_notices_res(&raw, &group_meta)?;

    // 按分组补拉：若某个非 newpush 官方分组在首次拉取中返回 0 条，单独以游标 0 兜底补拉一次，
    // 避免系统通知有数据时掩盖吧主通知分组漏拉。
    let mut seen_groups = std::collections::HashSet::new();
    for item in &items {
        if let Some(rest) = item.id.strip_prefix("im:")
            && let Some((gid_str, _)) = rest.split_once(':')
            && let Ok(gid) = gid_str.parse::<i64>()
        {
            seen_groups.insert(gid);
        }
    }
    let missing_pairs: Vec<(i64, i64)> = groups
        .iter()
        .filter(|g| {
            g.group_id < NEWPUSH_GROUP_ID_MIN
                && g.last_msg_id > 1
                && !seen_groups.contains(&g.group_id)
        })
        .map(|g| (g.group_id, 0))
        .collect();
    if !missing_pairs.is_empty() {
        let retry_body = encode_get_group_msgs(&missing_pairs, 1);
        if let Ok(retry_raw) = session.call(CMD_GET_GROUP_MSG, &retry_body, true, true).await
            && let Ok(retried) = parse_official_notices_res(&retry_raw, &group_meta)
        {
            let mut seen_ids: std::collections::HashSet<String> =
                items.iter().map(|it| it.id.clone()).collect();
            for it in retried {
                if seen_ids.insert(it.id.clone()) {
                    items.push(it);
                }
            }
            items.sort_by(|a, b| b.created_at.cmp(&a.created_at).then_with(|| b.id.cmp(&a.id)));
        }
    }
    session.close().await;
    Ok(items)
}

pub(crate) async fn fetch_private_messages(
    bduss: &str,
    stoken: Option<&str>,
    self_uid: i64,
    chat_uid: i64,
    cursor: i64,
) -> Result<PrivateMessageHistoryResponse, ImError> {
    fetch_private_messages_at(DEFAULT_IM_WS_URL, bduss, stoken, self_uid, chat_uid, cursor, true)
        .await
}

pub(crate) async fn fetch_private_messages_at(
    url: &str,
    bduss: &str,
    stoken: Option<&str>,
    self_uid: i64,
    chat_uid: i64,
    cursor: i64,
    encrypt_sec_key: bool,
) -> Result<PrivateMessageHistoryResponse, ImError> {
    let mut session = ImSession::connect(url, bduss, stoken, encrypt_sec_key).await?;
    let resolved_self_uid = if self_uid > 0 {
        self_uid
    } else {
        session.handshake.self_uid
    };
    let priv_gid = session.handshake.priv_group_id;
    let last_gid_msg = session.handshake.priv_last_msg_id;
    if priv_gid <= 0 {
        session.close().await;
        return Ok(PrivateMessageHistoryResponse {
            chat_uid,
            messages: vec![],
            has_more: false,
            next_cursor: 0,
            limited_notice: None,
        });
    }

    // 贴吧私信组消息 ID 为非连续大整数；首次拉取优先从最新窗口拉取，避免 `last_msg_id = 0` 空返。
    let query_last_id = if cursor > 0 {
        cursor.saturating_sub(PRIVATE_RECENT_MSG_ID_WINDOW).max(1)
    } else if last_gid_msg > 1 {
        last_gid_msg
            .saturating_sub(PRIVATE_RECENT_MSG_ID_WINDOW)
            .max(1)
    } else {
        0
    };
    let req_body = encode_get_group_msg(priv_gid, query_last_id, 1);
    let resp_res = session
        .call(CMD_GET_GROUP_MSG, &req_body, true, false)
        .await;
    let mut history = match resp_res {
        Ok(raw) => parse_group_msg_history(&raw, chat_uid, resolved_self_uid, cursor)?,
        Err(err) => {
            session.close().await;
            return Err(err);
        }
    };

    // 首次拉取若最近窗口内没有目标会话消息，扩大游标窗口再兜底拉取一次。
    if cursor <= 0 && history.messages.is_empty() && query_last_id > 1 {
        let wider_anchor = last_gid_msg
            .saturating_sub(PRIVATE_WIDER_MSG_ID_WINDOW)
            .max(1);
        let fallback_anchor = if wider_anchor < query_last_id {
            wider_anchor
        } else {
            1
        };
        let retry_body = encode_get_group_msg(priv_gid, fallback_anchor, 1);
        if let Ok(raw) = session
            .call(CMD_GET_GROUP_MSG, &retry_body, true, false)
            .await
            && let Ok(retried) =
                parse_group_msg_history(&raw, chat_uid, resolved_self_uid, cursor)
        {
            history = retried;
        }
    }

    session.close().await;
    tracing::debug!(
        chat_uid,
        count = history.messages.len(),
        "fetched private messages via native IM channel"
    );
    Ok(history)
}

/// 通过贴吧 App 原生私信通道发送一条私信。
pub(crate) async fn send_private_message(
    bduss: &str,
    stoken: Option<&str>,
    chat_uid: i64,
    content: &str,
) -> Result<SendPrivateMessageResponse, ImError> {
    send_private_message_at(DEFAULT_IM_WS_URL, bduss, stoken, chat_uid, content, true).await
}

pub(crate) async fn send_private_message_at(
    url: &str,
    bduss: &str,
    stoken: Option<&str>,
    chat_uid: i64,
    content: &str,
    encrypt_sec_key: bool,
) -> Result<SendPrivateMessageResponse, ImError> {
    tokio::time::timeout(SEND_TOTAL_TIMEOUT, async {
        let mut session = ImSession::connect(url, bduss, stoken, encrypt_sec_key).await?;
        let record_id = next_record_id(session.handshake.priv_last_msg_id);
        let body = encode_send_msg(chat_uid, content, record_id);
        let raw = match session.call(CMD_SEND_MSG, &body, true, false).await {
            Ok(raw) => raw,
            Err(err) => {
                session.close().await;
                return Err(err);
            }
        };
        session.close().await;
        let res = parse_send_msg_response(&raw)?;
        tracing::debug!(
            chat_uid,
            msg_id = res.msg_id,
            "sent private message via native IM channel"
        );
        Ok(res)
    })
    .await
    .map_err(|_| ImError::Transport("私信发送连接超时".into()))?
}

