//! 贴吧协议客户端。通过同一网关切换网络与进程内回放。
pub mod cache;
pub mod client;
mod dossier;
pub mod fixture;
pub mod gateway;
mod html;
pub(crate) mod im;
mod parse;
mod qr;
pub mod sign;
pub mod target;
pub mod test_guard;
mod wire;

pub use cache::{
    AccountRiskBreaker, CachedTiebaGateway, PersistedBreakerEntry, ReadCacheConfig, ReadCacheStats,
};
pub use client::{RealTiebaClient, decode_web_text};
pub use dossier::search_item as user_search_item_from_card;
pub use fixture::FixtureTiebaClient;
pub use gateway::*;
pub use im::build_official_notices_page;
pub use parse::{
    avatar as avatar_url_for_portrait, avatar_small as avatar_small_url_for_portrait,
    clean_portrait, clean_user_name, display_name_fallback, is_visually_blank_name,
    user_panel as parse_user_panel, userpost_json_indicates_hidden,
};
pub use target::{UserTarget, parse_user_target, unwrap_tieba_redirect_url};
pub use test_guard::{TestGuardError, TestWriteGuard};
