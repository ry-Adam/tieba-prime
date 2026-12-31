use crate::{gateway::*, unwrap_tieba_redirect_url, wire as w};
use chrono::{DateTime, Utc};
use serde_json::Value;
use tieba_prime_domain::*;

mod forum;
mod html_text;
mod keywords;
mod moderation;
mod search_feed;
mod sign;
mod social;
mod thread;

pub use forum::{
    extract_forum_id_json, extract_forum_name_json, forum, forum_meta_fallback,
};
#[cfg(test)]
pub use forum::feed_forum;
pub use html_text::{
    abbreviated_count, avatar, avatar_small, clean, clean_portrait, clean_user_name,
    display_name_fallback, is_visually_blank_name, looks_like_gbk_mojibake, num,
    recover_lossless_gbk_mojibake, restore_operator_name, string, strip_html_tags,
    strip_upload_placeholders, user_panel, userpost_json_indicates_hidden,
};
#[cfg(test)]
pub use html_text::gbk_lossy_signature;
pub use keywords::{keyword_auto_config, keyword_identify_page};
pub use moderation::{appeal, bawu_role, normalize_bawu_logs, team};
#[cfg(test)]
pub use moderation::normalize_bawu_log_item;
pub use search_feed::{
    extract_personalized_first_post_ids, hot_topic_parts, hot_topics, personalized_feed,
    search_posts, thread_search_results,
};
#[cfg(test)]
pub use search_feed::search_threads_as_feed;
pub use sign::{msign_outcomes, sign_forum_list};
pub use social::{
    agree_messages, card, enrich_user_card_from_profile_json, history, message_page,
    message_unread, official_bookmarks, private_send_degraded, send_private_message_response,
    user_fans_list, user_follow_list,
};
pub use thread::{
    comment, general_tab_threads, merge_thread_video_into_first_post, post, thread,
    video_info_to_media,
};
#[cfg(test)]
pub use thread::video_from_json;

use html_text::*;
use search_feed::*;
use social::*;
use thread::*;

#[cfg(test)]
mod tests;
