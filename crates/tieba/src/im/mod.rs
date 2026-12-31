//! 贴吧 App 原生私信长连接通道（纯 Rust TLS，零 OpenSSL）。
//!
//! 帧格式、密钥派生与消息字段对照公开协议实现（`aiotieba`）：
//! - 连接地址：`ws://im.tieba.baidu.com:8000`
//! - 握手扩展头：`Sec-WebSocket-Extensions: im_version=2.3`
//! - 9 字节帧头：`[flag: u8, cmd: u32 BE, req_id: u32 BE]`
//!   - `flag` 基础位 `0x08`
//!   - `0x40`：载荷经 gzip 压缩（先压缩后加密）
//!   - `0x80`：载荷经 AES-256-ECB + PKCS7 加密（密钥由 31 字节随机种子经 PBKDF2-HMAC-SHA1 派生）
//! - 业务命令号：
//!   - `1001`：客户端鉴权握手（明文发送）
//!   - `202003`：拉取消息组内容（加密发送）
//!   - `205001`：发送单聊私信（加密发送）

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes::Aes256;
use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use chrono::{DateTime, Utc};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, Mac};
use prost::Message;
use rand::RngCore;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Pkcs1v15Encrypt, RsaPublicKey};
use serde_json::Value;
use sha1::Sha1;
use tieba_prime_domain::{
    OfficialNoticeItem, OfficialNoticesPage, PrivateMessageHistoryResponse, PrivateMessageItem,
    PrivateMessageKind, PrivateMessageMedia, SendPrivateMessageResponse,
};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};


mod parse_notices;
mod parse_pm;
mod transport;
mod wire;

pub use parse_notices::build_official_notices_page;
pub(crate) use parse_notices::parse_official_notices_res;
pub(crate) use parse_pm::{
    parse_group_msg_history, parse_private_message_content, parse_send_msg_response,
};
pub(crate) use transport::{
    HandshakeInfo, OfficialGroupMeta, fetch_official_notices, fetch_private_messages,
    send_private_message,
};
pub(crate) use wire::{
    CMD_GET_GROUP_MSG, CMD_SEND_MSG, CMD_UPDATE_CLIENT_INFO, CommitPersonalMsgRes,
    DEFAULT_IM_WS_URL, GetGroupMsgRes, ImError, ImMsgInfo, derive_aes_key, encode_get_group_msg,
    encode_get_group_msgs, encode_send_msg, encode_update_client_info, ensure_rustls_provider,
    pack_frame, parse_update_client_info, unpack_frame,
};
#[cfg(test)]
use parse_pm::unescape_html_entities;
#[cfg(test)]
use transport::{
    fetch_official_notices_at, fetch_private_messages_at, send_private_message_at,
};
#[cfg(test)]
use wire::{
    CommitPersonalMsgResData, GetGroupMsgResData, GroupMsgBlock, ImBlockInfo, ImErrorProto,
    ImGroupInfo, ImUserInfo, UpdateClientInfoRes, UpdateClientInfoResData,
};

use parse_pm::*;
use wire::*;

#[cfg(test)]
mod tests;
