use super::*;

pub(crate) const DEFAULT_IM_WS_URL: &str = "ws://im.tieba.baidu.com:8000";
pub(super) const IM_EXTENSION_HEADER: &str = "im_version=2.3";
pub(super) const IM_SUBPROTOCOL_HEADER: &str = "chat";
pub(super) const IM_CHAT_VERSION: &str = "22.15.1.0";
pub(super) const IM_USER_AGENT: &str = "bdtb for Android 22.15.1.0";

pub(crate) const CMD_UPDATE_CLIENT_INFO: u32 = 1001;
pub(crate) const CMD_GET_GROUP_MSG: u32 = 202003;
pub(crate) const CMD_SEND_MSG: u32 = 205001;

pub(super) const FLAG_BASE: u8 = 0b0000_1000;
pub(super) const FLAG_GZIP: u8 = 0b0100_0000;
pub(super) const FLAG_AES: u8 = 0b1000_0000;
pub(super) const HEADER_LEN: usize = 9;
pub(super) const AES_BLOCK_SIZE: usize = 16;
pub(super) const WS_SEC_KEY_LEN: usize = 31;
pub(super) const WS_AES_KEY_LEN: usize = 32;
pub(super) const WS_PBKDF2_SALT: &[u8] = b"\xa4\x0b\xc8\x34\xd6\x95\xf3\x13";
pub(super) const WS_PBKDF2_ITERS: u32 = 5;

pub(super) const GROUP_TYPE_PRIVATE_MSG: i32 = 6;
pub(super) const MSG_TYPE_PRIVATE_TEXT: i32 = 1;
pub(super) const MSG_TYPE_BADGE_SYNC: i32 = 10;
pub(super) const MSG_TYPE_READ_RECEIPT: i32 = 22;
pub(super) const NEWPUSH_GROUP_ID_MIN: i64 = 200_000_000_000;
pub(super) const PRIVATE_RECENT_MSG_ID_WINDOW: i64 = 1_000_000_000;
pub(super) const PRIVATE_WIDER_MSG_ID_WINDOW: i64 = 10_000_000_000;

pub(super) const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
pub(super) const IO_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const SEND_TOTAL_TIMEOUT: Duration = Duration::from_millis(3500);
pub(super) const MAX_SKIPPED_FRAMES: usize = 32;

/// 贴吧 IM 握手使用的 RSA 公钥（SPKI DER Base64，公开常量）。
pub(super) const WS_RSA_PUBLIC_KEY_B64: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEAwQpwBZxXJV/JVRF/uNfyMSdu7YWwRNLM8+2xbniGp2iIQHOikPpTYQjlQgMi1uvq1kZpJ32rHo3hkwjy2l0lFwr3u4Hk2Wk7vnsqYQjAlYlK0TCzjpmiI+OiPOUNVtbWHQiLiVqFtzvpvi4AU7C1iKGvc/4IS45WjHxeScHhnZZ7njS4S1UgNP/GflRIbzgbBhyZ9kEW5/OO5YfG1fy6r4KSlDJw4o/mw5XhftyIpL+5ZBVBC6E1EIiP/dd9AbK62VV1PByfPMHMixpxI3GM2qwcmFsXcCcgvUXJBa9k6zP8dDQ3csCM2QNT+CQAOxthjtp/TFWaD7MzOdsIYb3THwIDAQAB";

pub(super) type HmacSha1 = Hmac<Sha1>;
pub(super) type WsStream = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// 原生 IM 通道内部错误。对外文案均为自然中文，不含任何协议/加密术语。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ImError {
    /// 网络、超时、握手或解包异常，调用方可安全回退到网页通道。
    Transport(String),
    /// 服务端明确拒绝（业务错误或发信受限）。
    Rejected { code: i32, message: String },
}

impl std::fmt::Display for ImError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport(msg) => f.write_str(msg),
            Self::Rejected { message, .. } => f.write_str(message),
        }
    }
}

/// 幂等安装 rustls 默认加密后端（ring），避免多处调用重复触发。
pub(crate) fn ensure_rustls_provider() {
    static INIT: OnceLock<()> = OnceLock::new();
    INIT.get_or_init(|| {
        // 工作区统一使用纯 Rust 的 ring 后端（避免引入额外 C/CMake 依赖影响跨端编译）。
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

// ---------------------------------------------------------------------------
// 密钥派生、加解密与压缩
// ---------------------------------------------------------------------------

/// PBKDF2-HMAC-SHA1（5 轮，导出 32 字节 AES-256 密钥）。
pub(crate) fn derive_aes_key(ws_sec_key: &[u8]) -> [u8; WS_AES_KEY_LEN] {
    let mut dk = [0u8; WS_AES_KEY_LEN];
    let mut block_idx: u32 = 1;
    let mut offset = 0usize;
    while offset < WS_AES_KEY_LEN {
        let mut mac =
            <HmacSha1 as Mac>::new_from_slice(ws_sec_key).expect("HMAC key accepts any size");
        mac.update(WS_PBKDF2_SALT);
        mac.update(&block_idx.to_be_bytes());
        let mut u = mac.finalize().into_bytes();
        let mut t = u;
        for _ in 1..WS_PBKDF2_ITERS {
            let mut m =
                <HmacSha1 as Mac>::new_from_slice(ws_sec_key).expect("HMAC key accepts any size");
            m.update(&u);
            u = m.finalize().into_bytes();
            for (dst, src) in t.iter_mut().zip(u.iter()) {
                *dst ^= *src;
            }
        }
        let take = (WS_AES_KEY_LEN - offset).min(t.len());
        dk[offset..offset + take].copy_from_slice(&t[..take]);
        offset += take;
        block_idx += 1;
    }
    dk
}

pub(super) fn pkcs7_pad(data: &[u8]) -> Vec<u8> {
    let rem = data.len() % AES_BLOCK_SIZE;
    let pad = AES_BLOCK_SIZE - rem;
    let mut out = Vec::with_capacity(data.len() + pad);
    out.extend_from_slice(data);
    out.resize(data.len() + pad, pad as u8);
    out
}

pub(super) fn pkcs7_unpad(data: &[u8]) -> Result<Vec<u8>, ImError> {
    if data.is_empty() || !data.len().is_multiple_of(AES_BLOCK_SIZE) {
        return Err(ImError::Transport("消息数据长度异常".into()));
    }
    let pad = *data.last().unwrap_or(&0) as usize;
    if pad == 0 || pad > AES_BLOCK_SIZE || pad > data.len() {
        return Err(ImError::Transport("消息数据校验失败".into()));
    }
    if !data[data.len() - pad..].iter().all(|&b| b as usize == pad) {
        return Err(ImError::Transport("消息数据校验失败".into()));
    }
    Ok(data[..data.len() - pad].to_vec())
}

pub(crate) fn aes_ecb_encrypt(key: &[u8; WS_AES_KEY_LEN], plaintext: &[u8]) -> Vec<u8> {
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut buf = pkcs7_pad(plaintext);
    for chunk in buf.as_chunks_mut::<AES_BLOCK_SIZE>().0 {
        cipher.encrypt_block(GenericArray::from_mut_slice(chunk));
    }
    buf
}

pub(crate) fn aes_ecb_decrypt(
    key: &[u8; WS_AES_KEY_LEN],
    ciphertext: &[u8],
) -> Result<Vec<u8>, ImError> {
    if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(AES_BLOCK_SIZE) {
        return Err(ImError::Transport("消息数据长度异常".into()));
    }
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut buf = ciphertext.to_vec();
    for chunk in buf.as_chunks_mut::<AES_BLOCK_SIZE>().0 {
        cipher.decrypt_block(GenericArray::from_mut_slice(chunk));
    }
    pkcs7_unpad(&buf)
}

pub(super) fn gzip_compress(data: &[u8]) -> Result<Vec<u8>, ImError> {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::new(6));
    encoder
        .write_all(data)
        .map_err(|_| ImError::Transport("消息编码失败".into()))?;
    encoder
        .finish()
        .map_err(|_| ImError::Transport("消息编码失败".into()))
}

pub(super) fn gzip_decompress(data: &[u8]) -> Result<Vec<u8>, ImError> {
    let mut decoder = GzDecoder::new(data);
    let mut out = Vec::new();
    decoder
        .read_to_end(&mut out)
        .map_err(|_| ImError::Transport("消息解析失败".into()))?;
    Ok(out)
}

pub(super) fn rsa_encrypt_sec_key(ws_sec_key: &[u8]) -> Result<Vec<u8>, ImError> {
    let der = BASE64
        .decode(WS_RSA_PUBLIC_KEY_B64)
        .map_err(|_| ImError::Transport("通道初始化失败".into()))?;
    let pub_key = RsaPublicKey::from_public_key_der(&der)
        .map_err(|_| ImError::Transport("通道初始化失败".into()))?;
    let mut rng = rand::thread_rng();
    pub_key
        .encrypt(&mut rng, Pkcs1v15Encrypt, ws_sec_key)
        .map_err(|_| ImError::Transport("通道初始化失败".into()))
}

// ---------------------------------------------------------------------------
// 9 字节二进制帧编解码
// ---------------------------------------------------------------------------

pub(crate) fn pack_frame(
    cmd: u32,
    req_id: u32,
    payload: &[u8],
    aes_key: Option<&[u8; WS_AES_KEY_LEN]>,
    compress: bool,
) -> Result<Vec<u8>, ImError> {
    let mut flag = FLAG_BASE;
    let mut body = if compress {
        flag |= FLAG_GZIP;
        gzip_compress(payload)?
    } else {
        payload.to_vec()
    };
    if let Some(key) = aes_key {
        flag |= FLAG_AES;
        body = aes_ecb_encrypt(key, &body);
    }
    let mut frame = Vec::with_capacity(HEADER_LEN + body.len());
    frame.push(flag);
    frame.extend_from_slice(&cmd.to_be_bytes());
    frame.extend_from_slice(&req_id.to_be_bytes());
    frame.extend_from_slice(&body);
    Ok(frame)
}

pub(crate) fn unpack_frame(
    raw: &[u8],
    aes_key: Option<&[u8; WS_AES_KEY_LEN]>,
) -> Result<(u32, u32, Vec<u8>), ImError> {
    if raw.len() < HEADER_LEN {
        return Err(ImError::Transport("消息响应格式异常".into()));
    }
    let flag = raw[0];
    let cmd = u32::from_be_bytes([raw[1], raw[2], raw[3], raw[4]]);
    let req_id = u32::from_be_bytes([raw[5], raw[6], raw[7], raw[8]]);
    let mut body = raw[HEADER_LEN..].to_vec();

    if flag & FLAG_AES != 0 {
        let key = aes_key.ok_or_else(|| ImError::Transport("缺少会话密钥".into()))?;
        body = aes_ecb_decrypt(key, &body)?;
    }
    if flag & FLAG_GZIP != 0 {
        body = gzip_decompress(&body)?;
    }
    Ok((cmd, req_id, body))
}

// ---------------------------------------------------------------------------
// Protobuf 消息结构（字段编号对齐贴吧 App 协议）
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq, Message)]
pub(crate) struct ImErrorProto {
    #[prost(int32, tag = "1")]
    pub errorno: i32,
    #[prost(string, tag = "2")]
    pub errmsg: String,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct ImUserInfo {
    #[prost(int64, tag = "1")]
    pub user_id: i64,
    #[prost(string, tag = "2")]
    pub user_name: String,
    #[prost(string, tag = "4")]
    pub portrait: String,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct ImGroupInfo {
    #[prost(int64, tag = "1")]
    pub group_id: i64,
    #[prost(int32, tag = "20")]
    pub group_type: i32,
    #[prost(int64, tag = "21")]
    pub last_msg_id: i64,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct UpdateClientInfoReq {
    #[prost(string, tag = "1")]
    pub cuid: String,
    #[prost(message, optional, tag = "2")]
    pub data: Option<UpdateClientInfoReqData>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct UpdateClientInfoReqData {
    #[prost(string, tag = "1")]
    pub bduss: String,
    #[prost(string, tag = "2")]
    pub device: String,
    #[prost(bytes = "vec", tag = "3")]
    pub secret_key: Vec<u8>,
    #[prost(string, tag = "12")]
    pub stoken: String,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct UpdateClientInfoRes {
    #[prost(message, optional, tag = "1")]
    pub error: Option<ImErrorProto>,
    #[prost(message, optional, tag = "2")]
    pub data: Option<UpdateClientInfoResData>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct UpdateClientInfoResData {
    #[prost(message, repeated, tag = "1")]
    pub group_info: Vec<ImGroupInfo>,
    #[prost(message, optional, tag = "2")]
    pub user_info: Option<ImUserInfo>,
    #[prost(int64, tag = "6")]
    pub is_user_available: i64,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct GetGroupMsgReq {
    #[prost(string, tag = "1")]
    pub cuid: String,
    #[prost(message, optional, tag = "2")]
    pub data: Option<GetGroupMsgReqData>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct GetGroupMsgReqData {
    #[prost(message, repeated, tag = "6")]
    pub group_mids: Vec<GroupLastId>,
    #[prost(string, tag = "7")]
    pub gettype: String,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct GroupLastId {
    #[prost(int64, tag = "1")]
    pub group_id: i64,
    #[prost(int64, tag = "2")]
    pub last_msg_id: i64,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct GetGroupMsgRes {
    #[prost(message, optional, tag = "1")]
    pub error: Option<ImErrorProto>,
    #[prost(message, optional, tag = "2")]
    pub data: Option<GetGroupMsgResData>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct GetGroupMsgResData {
    #[prost(message, repeated, tag = "1")]
    pub group_info: Vec<GroupMsgBlock>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct GroupMsgBlock {
    #[prost(message, optional, tag = "1")]
    pub group_info: Option<ImGroupInfo>,
    #[prost(message, repeated, tag = "2")]
    pub msg_list: Vec<ImMsgInfo>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct ImMsgInfo {
    #[prost(int64, tag = "1")]
    pub msg_id: i64,
    #[prost(int32, tag = "3")]
    pub msg_type: i32,
    #[prost(string, tag = "5")]
    pub content: String,
    #[prost(int32, tag = "8")]
    pub create_time: i32,
    #[prost(message, optional, tag = "10")]
    pub user_info: Option<ImUserInfo>,
    /// 私信接收方信息（真实协议 tag 12）。有了它就能从收件/发件聚合组 `group_type=6`
    /// 里精确筛出「我发给目标联系人」的历史消息，避免自己发过的消息被误丢弃。
    #[prost(message, optional, tag = "12")]
    pub to_user_info: Option<ImUserInfo>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct CommitPersonalMsgReq {
    #[prost(message, optional, tag = "1")]
    pub data: Option<CommitPersonalMsgReqData>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct CommitPersonalMsgReqData {
    #[prost(int64, tag = "2")]
    pub to_uid: i64,
    #[prost(int32, tag = "3")]
    pub msg_type: i32,
    #[prost(string, tag = "4")]
    pub content: String,
    #[prost(int64, tag = "6")]
    pub record_id: i64,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct CommitPersonalMsgRes {
    #[prost(message, optional, tag = "1")]
    pub error: Option<ImErrorProto>,
    #[prost(message, optional, tag = "2")]
    pub data: Option<CommitPersonalMsgResData>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct CommitPersonalMsgResData {
    #[prost(int64, tag = "1")]
    pub msg_id: i64,
    #[prost(int64, tag = "2")]
    pub group_id: i64,
    #[prost(int64, tag = "3")]
    pub record_id: i64,
    #[prost(int64, tag = "4")]
    pub to_uid: i64,
    #[prost(int32, tag = "5")]
    pub to_user_type: i32,
    #[prost(message, optional, tag = "6")]
    pub block_info: Option<ImBlockInfo>,
}

#[derive(Clone, PartialEq, Message)]
pub(crate) struct ImBlockInfo {
    #[prost(int32, tag = "1")]
    pub block_errno: i32,
    #[prost(string, tag = "2")]
    pub block_errmsg: String,
}

// ---------------------------------------------------------------------------
// 请求构造与响应解析
// ---------------------------------------------------------------------------

pub(super) fn im_cuid() -> String {
    format!("-|com.baidu.tieba{IM_CHAT_VERSION}")
}

pub(super) fn minimal_device_json() -> String {
    serde_json::json!({
        "_client_type": "2",
        "_client_version": IM_CHAT_VERSION,
        "from": "tieba",
        "is_teenager": "0",
    })
    .to_string()
}

pub(crate) fn encode_update_client_info(
    bduss: &str,
    stoken: Option<&str>,
    encrypted_sec_key: Vec<u8>,
) -> Vec<u8> {
    UpdateClientInfoReq {
        cuid: im_cuid(),
        data: Some(UpdateClientInfoReqData {
            bduss: bduss.to_string(),
            device: minimal_device_json(),
            secret_key: encrypted_sec_key,
            stoken: stoken.unwrap_or_default().to_string(),
        }),
    }
    .encode_to_vec()
}

pub(crate) fn encode_get_group_msg(group_id: i64, last_msg_id: i64, get_type: i32) -> Vec<u8> {
    encode_get_group_msgs(&[(group_id, last_msg_id)], get_type)
}

pub(crate) fn encode_get_group_msgs(groups: &[(i64, i64)], get_type: i32) -> Vec<u8> {
    GetGroupMsgReq {
        cuid: im_cuid(),
        data: Some(GetGroupMsgReqData {
            group_mids: groups
                .iter()
                .map(|&(group_id, last_msg_id)| GroupLastId {
                    group_id,
                    last_msg_id: last_msg_id.max(0),
                })
                .collect(),
            gettype: get_type.to_string(),
        }),
    }
    .encode_to_vec()
}

pub(crate) fn encode_send_msg(to_uid: i64, content: &str, record_id: i64) -> Vec<u8> {
    CommitPersonalMsgReq {
        data: Some(CommitPersonalMsgReqData {
            to_uid,
            msg_type: MSG_TYPE_PRIVATE_TEXT,
            content: content.to_string(),
            record_id,
        }),
    }
    .encode_to_vec()
}

pub(crate) fn parse_update_client_info(raw: &[u8]) -> Result<HandshakeInfo, ImError> {
    let res = UpdateClientInfoRes::decode(raw)
        .map_err(|_| ImError::Transport("私信通道鉴权响应解析失败".into()))?;
    if let Some(err) = res.error.as_ref()
        && err.errorno != 0
    {
        return Err(ImError::Rejected {
            code: err.errorno,
            message: sanitize_im_message(&err.errmsg, "私信通道鉴权未通过，请稍后重试"),
        });
    }
    let data = res
        .data
        .ok_or_else(|| ImError::Transport("私信通道未返回会话信息".into()))?;
    let user_id = data
        .user_info
        .as_ref()
        .map(|u| u.user_id)
        .filter(|&id| id > 0)
        .unwrap_or(data.is_user_available);
    let priv_group = data
        .group_info
        .iter()
        .find(|g| g.group_type == GROUP_TYPE_PRIVATE_MSG && g.group_id > 0);
    let official_groups = data
        .group_info
        .iter()
        .filter(|g| g.group_type != GROUP_TYPE_PRIVATE_MSG && g.group_id > 0)
        .map(|g| OfficialGroupMeta {
            group_id: g.group_id,
            group_type: g.group_type,
            last_msg_id: g.last_msg_id,
        })
        .collect();
    Ok(HandshakeInfo {
        self_uid: user_id,
        priv_group_id: priv_group.map(|g| g.group_id).unwrap_or(0),
        priv_last_msg_id: priv_group.map(|g| g.last_msg_id).unwrap_or(0),
        official_groups,
    })
}

