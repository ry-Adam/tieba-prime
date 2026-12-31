//! 仅声明当前接口使用的 protobuf 字段。字段号对照 aiotieba 4.9.0 的
//! *Idl 描述文件。未使用的字段交给 prost 跳过，构建无需安装 protoc。
use prost::Message;
use serde::Deserialize;

#[derive(Message)]
pub struct Request {
    #[prost(bytes, tag = "1")]
    pub data: Vec<u8>,
}
#[derive(Message)]
pub struct Response {
    #[prost(bytes, optional, tag = "1")]
    pub first: Option<Vec<u8>>,
    #[prost(bytes, optional, tag = "2")]
    pub second: Option<Vec<u8>>,
}

#[derive(Clone, Message)]
pub struct Common {
    #[prost(int32, tag = "1")]
    pub client_type: i32,
    #[prost(string, tag = "2")]
    pub client_version: String,
    #[prost(string, tag = "10")]
    pub bduss: String,
}

#[derive(Clone, Message)]
pub struct Error {
    #[prost(int32, tag = "1")]
    pub errorno: i32,
}

#[derive(Clone, Message)]
pub struct FeedReq {
    #[prost(message, required, tag = "39")]
    pub common: Common,
    #[prost(string, tag = "1")]
    pub kw: String,
    #[prost(int32, tag = "2")]
    pub rn: i32,
    #[prost(int32, tag = "3")]
    pub rn_need: i32,
    #[prost(int32, tag = "4")]
    pub is_good: i32,
    #[prost(int32, tag = "5")]
    pub cid: i32,
    #[prost(int32, tag = "15")]
    pub pn: i32,
    #[prost(int32, tag = "47")]
    pub sort_type: i32,
    #[prost(int32, tag = "59")]
    pub is_default_navtab: i32,
}

#[derive(Clone, Message)]
pub struct PostsReq {
    #[prost(message, required, tag = "25")]
    pub common: Common,
    #[prost(int64, tag = "4")]
    pub kz: i64,
    #[prost(int32, tag = "5")]
    pub lz: i32,
    #[prost(int32, tag = "6")]
    pub r: i32,
    #[prost(int64, tag = "7")]
    pub pid: i64,
    #[prost(int32, tag = "8")]
    pub with_floor: i32,
    #[prost(int32, tag = "9")]
    pub floor_rn: i32,
    #[prost(int32, tag = "13")]
    pub rn: i32,
    #[prost(int32, tag = "18")]
    pub pn: i32,
}

#[derive(Clone, Message)]
pub struct CommentsReq {
    #[prost(message, required, tag = "9")]
    pub common: Common,
    #[prost(int64, tag = "1")]
    pub kz: i64,
    #[prost(int64, tag = "2")]
    pub pid: i64,
    #[prost(int32, tag = "4")]
    pub pn: i32,
}

#[derive(Clone, Message)]
pub struct ProfileReq {
    #[prost(int64, tag = "1")]
    pub uid: i64,
    #[prost(uint32, tag = "2")]
    pub need_post_count: u32,
    #[prost(message, required, tag = "9")]
    pub common: Common,
    #[prost(int32, tag = "15")]
    pub page: i32,
    #[prost(string, tag = "16")]
    pub friend_uid_portrait: String,
}

#[derive(Clone, Message)]
pub struct TiebaIdReq {
    #[prost(message, required, tag = "1")]
    pub common: Common,
    #[prost(string, tag = "2")]
    pub tieba_uid: String,
}

#[derive(Clone, Message)]
pub struct HistoryReq {
    #[prost(int64, tag = "1")]
    pub uid: i64,
    #[prost(uint32, tag = "2")]
    pub rn: u32,
    #[prost(uint32, tag = "5")]
    pub need_content: u32,
    #[prost(uint32, tag = "26")]
    pub pn: u32,
    #[prost(message, required, tag = "27")]
    pub common: Common,
}

#[derive(Clone, Message)]
pub struct BawuReq {
    #[prost(message, required, tag = "1")]
    pub common: Common,
    #[prost(int64, tag = "2")]
    pub fid: i64,
}

#[derive(Clone, Message)]
pub struct ForumReq {
    #[prost(int64, tag = "1")]
    pub forum_id: i64,
    #[prost(message, required, tag = "2")]
    pub common: Common,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct User {
    #[prost(int64, tag = "2")]
    pub id: i64,
    #[prost(string, tag = "3")]
    pub name: String,
    #[prost(string, tag = "4")]
    pub name_show: String,
    #[prost(string, tag = "5")]
    pub portrait: String,
    #[prost(int32, tag = "23")]
    pub level_id: i32,
    #[prost(int32, tag = "25")]
    pub is_bawu: i32,
    #[prost(int32, tag = "30")]
    pub fans_num: i32,
    #[prost(int32, tag = "31")]
    pub concern_num: i32,
    #[prost(int32, tag = "37")]
    pub post_num: i32,
    #[prost(string, tag = "38")]
    pub tb_age: String,
    #[prost(message, optional, tag = "45")]
    pub priv_sets: Option<Privacy>,
    #[prost(string, tag = "120")]
    pub tieba_uid: String,
    #[prost(string, tag = "127")]
    pub ip_address: String,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct Privacy {
    #[prost(int32, tag = "4")]
    pub post: i32,
}

#[derive(Clone, Message)]
pub struct Paging {
    #[prost(int32, tag = "3")]
    pub current_page: i32,
    #[prost(int32, tag = "5")]
    pub total_page: i32,
    #[prost(int32, tag = "6")]
    pub has_more: i32,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct Fragment {
    #[prost(uint32, tag = "1")]
    #[serde(rename = "type")]
    pub kind: u32,
    #[prost(string, tag = "2")]
    pub text: String,
    #[prost(string, tag = "3")]
    pub link: String,
    #[prost(string, tag = "4")]
    pub src: String,
    #[prost(string, tag = "8")]
    pub cdn_src: String,
    #[prost(string, tag = "9")]
    pub big_cdn_src: String,
    #[prost(string, tag = "11")]
    pub c: String,
    #[prost(int64, tag = "15")]
    pub uid: i64,
    #[prost(uint32, tag = "18")]
    pub width: u32,
    #[prost(uint32, tag = "19")]
    pub height: u32,
    #[prost(string, tag = "25")]
    pub origin_src: String,
    #[prost(string, tag = "49")]
    pub portrait: String,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct Agree {
    #[prost(int64, tag = "1")]
    pub agree_num: i64,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct AlaInfo {
    #[prost(uint64, tag = "1")]
    pub live_id: u64,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct VideoInfo {
    #[prost(string, optional, tag = "1")]
    pub video_md5: Option<String>,
    #[prost(string, optional, tag = "2")]
    pub video_url: Option<String>,
    #[prost(uint32, optional, tag = "3")]
    pub video_duration: Option<u32>,
    #[prost(uint32, optional, tag = "4")]
    pub video_width: Option<u32>,
    #[prost(uint32, optional, tag = "5")]
    pub video_height: Option<u32>,
    #[prost(string, optional, tag = "6")]
    pub thumbnail_url: Option<String>,
    #[prost(string, optional, tag = "22")]
    pub frame_thumbnail_url: Option<String>,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct Thread {
    #[prost(int64, tag = "1")]
    pub id: i64,
    #[prost(string, tag = "3")]
    pub title: String,
    #[prost(int32, tag = "4")]
    pub reply_num: i32,
    #[prost(int32, tag = "5")]
    pub view_num: i32,
    #[prost(int32, tag = "7")]
    pub last_time_int: i32,
    #[prost(int32, tag = "9")]
    pub is_top: i32,
    #[prost(int32, tag = "10")]
    pub is_good: i32,
    #[prost(message, optional, tag = "18")]
    pub author: Option<User>,
    #[prost(int64, tag = "27")]
    pub fid: i64,
    #[prost(string, tag = "28")]
    pub fname: String,
    #[prost(int64, tag = "40")]
    pub first_post_id: i64,
    #[prost(int32, tag = "45")]
    pub create_time: i32,
    #[prost(int64, tag = "56")]
    pub author_id: i64,
    #[prost(uint32, tag = "59")]
    pub is_ad: u32,
    #[prost(message, optional, tag = "79")]
    pub video_info: Option<VideoInfo>,
    #[prost(message, optional, tag = "113")]
    pub ala_info: Option<AlaInfo>,
    #[prost(message, optional, tag = "126")]
    pub agree: Option<Agree>,
    #[prost(message, repeated, tag = "142")]
    pub first_post_content: Vec<Fragment>,
    #[prost(int32, tag = "148")]
    pub is_livepost: i32,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct Post {
    #[prost(int64, tag = "1")]
    pub id: i64,
    #[prost(uint32, tag = "3")]
    pub floor: u32,
    #[prost(uint32, tag = "4")]
    pub time: u32,
    #[prost(message, repeated, tag = "5")]
    pub content: Vec<Fragment>,
    #[prost(uint32, tag = "13")]
    pub sub_post_number: u32,
    #[prost(int64, tag = "19")]
    pub author_id: i64,
    #[prost(message, optional, tag = "15")]
    pub sub_post_list: Option<Preview>,
    #[prost(message, optional, tag = "23")]
    pub author: Option<User>,
    #[prost(message, optional, tag = "37")]
    pub agree: Option<Agree>,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct Preview {
    #[prost(message, repeated, tag = "2")]
    pub sub_post_list: Vec<Comment>,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct Comment {
    #[prost(int64, tag = "1")]
    pub id: i64,
    #[prost(message, repeated, tag = "2")]
    pub content: Vec<Fragment>,
    #[prost(uint32, tag = "3")]
    pub time: u32,
    #[prost(int64, tag = "4")]
    pub author_id: i64,
    #[prost(message, optional, tag = "7")]
    pub author: Option<User>,
}

#[derive(Clone, Message)]
pub struct Forum {
    #[prost(int64, tag = "1")]
    pub id: i64,
    #[prost(string, tag = "2")]
    pub name: String,
}

/// `FrsPage/Classify.proto`：精华子分类项。
#[derive(Clone, Message)]
pub struct Classify {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(int64, tag = "2")]
    pub id: i64,
    #[prost(int32, tag = "3")]
    pub class_id: i32,
    #[prost(string, tag = "4")]
    pub class_name: String,
}

/// `FrsTabInfo.proto`：吧内导航分区页签。
#[derive(Clone, Message)]
pub struct FrsTabInfo {
    #[prost(int32, tag = "1")]
    pub tab_id: i32,
    #[prost(int32, tag = "2")]
    pub tab_type: i32,
    #[prost(string, tag = "3")]
    pub tab_name: String,
    #[prost(string, tag = "4")]
    pub tab_url: String,
    #[prost(int32, tag = "7")]
    pub is_general_tab: i32,
}

/// `FrsPage/NavTabInfo.proto`：吧内导航分区容器。
#[derive(Clone, Message)]
pub struct NavTabInfo {
    #[prost(message, repeated, tag = "1")]
    pub tab: Vec<FrsTabInfo>,
}

#[derive(Clone, Message)]
pub struct FeedForum {
    #[prost(int64, tag = "1")]
    pub id: i64,
    #[prost(string, tag = "2")]
    pub name: String,
    #[prost(string, tag = "8")]
    pub level_name: String,
    #[prost(int32, tag = "9")]
    pub member_num: i32,
    #[prost(int32, tag = "10")]
    pub thread_num: i32,
    #[prost(int32, tag = "11")]
    pub post_num: i32,
    #[prost(int32, tag = "13")]
    pub cur_score: i32,
    #[prost(int32, tag = "14")]
    pub levelup_score: i32,
    #[prost(message, repeated, tag = "21")]
    pub good_classify: Vec<Classify>,
    #[prost(string, tag = "25")]
    pub slogan: String,
    #[prost(int32, tag = "35")]
    pub level_id: i32,
}

#[derive(Clone, Message)]
pub struct Feed {
    #[prost(message, required, tag = "2")]
    pub forum: FeedForum,
    #[prost(message, required, tag = "4")]
    pub page: Paging,
    #[prost(message, repeated, tag = "7")]
    pub thread_list: Vec<Thread>,
    #[prost(message, repeated, tag = "17")]
    pub user_list: Vec<User>,
    #[prost(message, optional, tag = "37")]
    pub nav_tab_info: Option<NavTabInfo>,
}

#[derive(Clone, Message)]
pub struct Posts {
    #[prost(message, required, tag = "2")]
    pub forum: Forum,
    #[prost(message, required, tag = "3")]
    pub page: Paging,
    #[prost(message, repeated, tag = "6")]
    pub post_list: Vec<Post>,
    #[prost(message, required, tag = "8")]
    pub thread: Thread,
    #[prost(message, repeated, tag = "13")]
    pub user_list: Vec<User>,
    #[prost(int64, tag = "37")]
    pub thread_freq_num: i64,
}

#[derive(Clone, Message)]
pub struct Comments {
    #[prost(message, required, tag = "1")]
    pub page: Paging,
    #[prost(message, required, tag = "3")]
    pub post: Post,
    #[prost(message, repeated, tag = "4")]
    pub subpost_list: Vec<Comment>,
    #[prost(message, required, tag = "5")]
    pub thread: Thread,
    #[prost(message, required, tag = "6")]
    pub forum: Forum,
}

#[derive(Clone, Message)]
pub struct Profile {
    #[prost(message, required, tag = "1")]
    pub user: User,
}

#[derive(Clone, Message)]
pub struct History {
    #[prost(message, repeated, tag = "1")]
    pub post_list: Vec<Record>,
}

#[derive(Clone, Message)]
pub struct Record {
    #[prost(int64, tag = "1")]
    pub forum_id: i64,
    #[prost(int64, tag = "2")]
    pub thread_id: i64,
    #[prost(int64, tag = "3")]
    pub post_id: i64,
    #[prost(int32, tag = "4")]
    pub is_thread: i32,
    #[prost(string, tag = "6")]
    pub forum_name: String,
    #[prost(string, tag = "7")]
    pub title: String,
    #[prost(message, repeated, tag = "8")]
    pub content: Vec<Entry>,
    #[prost(string, tag = "10")]
    pub user_name: String,
    #[prost(int64, tag = "15")]
    pub first_post_id: i64,
    #[prost(int64, tag = "18")]
    pub user_id: i64,
    #[prost(string, tag = "19")]
    pub user_portrait: String,
    #[prost(string, tag = "35")]
    pub name_show: String,
}

#[derive(Clone, Message)]
pub struct Entry {
    #[prost(message, repeated, tag = "1")]
    pub post_content: Vec<Fragment>,
    #[prost(int64, tag = "2")]
    pub create_time: i64,
    #[prost(int64, tag = "3")]
    pub post_type: i64,
    #[prost(int64, tag = "4")]
    pub post_id: i64,
    #[prost(uint32, tag = "5")]
    pub floor: u32,
}

#[derive(Clone, Message)]
pub struct Team {
    #[prost(message, required, tag = "1")]
    pub bawu_team_info: Bawu,
}

#[derive(Clone, Message)]
pub struct Bawu {
    #[prost(message, repeated, tag = "2")]
    pub bawu_team_list: Vec<Group>,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct Group {
    #[prost(string, tag = "1")]
    pub role_name: String,
    #[prost(message, repeated, tag = "2")]
    pub role_info: Vec<Member>,
}

#[derive(Clone, Message, Deserialize)]
#[serde(default)]
pub struct Member {
    #[prost(int64, tag = "2")]
    pub user_id: i64,
    #[prost(string, tag = "4")]
    pub role_name: String,
    #[prost(string, tag = "5")]
    pub portrait: String,
    #[prost(string, tag = "8")]
    pub user_name: String,
    #[prost(string, tag = "9")]
    pub name_show: String,
}

#[derive(Clone, Message)]
pub struct ForumDetail {
    #[prost(message, required, tag = "1")]
    pub forum_info: ForumInfo,
}

#[derive(Clone, Message)]
pub struct ForumInfo {
    #[prost(int64, tag = "2")]
    pub forum_id: i64,
    #[prost(string, tag = "3")]
    pub forum_name: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_req_encodes_good_cid_and_default_navtab() {
        let req = FeedReq {
            common: Common::default(),
            kw: "话题讨论".into(),
            rn: 30,
            rn_need: 35,
            is_good: 1,
            cid: 42,
            pn: 0,
            sort_type: 0,
            is_default_navtab: 0,
        };
        let bytes = req.encode_to_vec();
        let decoded = FeedReq::decode(bytes.as_slice()).unwrap();
        assert_eq!(decoded.kw, "话题讨论");
        assert_eq!(decoded.is_good, 1);
        assert_eq!(decoded.cid, 42);
        assert_eq!(decoded.is_default_navtab, 0);
    }

    #[test]
    fn feed_forum_classify_and_nav_tab_roundtrip() {
        let feed = Feed {
            forum: FeedForum {
                id: 1001,
                name: "测试吧".into(),
                level_name: "核心吧友".into(),
                member_num: 1200,
                thread_num: 50,
                post_num: 800,
                cur_score: 1325,
                levelup_score: 2000,
                good_classify: vec![Classify {
                    name: String::new(),
                    id: 0,
                    class_id: 7,
                    class_name: "史料归档".into(),
                }],
                slogan: "清爽无广告".into(),
                level_id: 9,
            },
            page: Paging::default(),
            thread_list: vec![],
            user_list: vec![],
            nav_tab_info: Some(NavTabInfo {
                tab: vec![FrsTabInfo {
                    tab_id: 103,
                    tab_type: 20,
                    tab_name: "史料专区".into(),
                    tab_url: String::new(),
                    is_general_tab: 1,
                }],
            }),
        };
        let bytes = feed.encode_to_vec();
        let decoded = Feed::decode(bytes.as_slice()).unwrap();
        assert_eq!(decoded.forum.level_id, 9);
        assert_eq!(decoded.forum.cur_score, 1325);
        assert_eq!(decoded.forum.levelup_score, 2000);
        assert_eq!(decoded.forum.good_classify[0].class_id, 7);
        assert_eq!(decoded.forum.good_classify[0].class_name, "史料归档");
        let tabs = decoded.nav_tab_info.unwrap().tab;
        assert_eq!(tabs[0].tab_id, 103);
        assert_eq!(tabs[0].tab_name, "史料专区");
        assert_eq!(tabs[0].is_general_tab, 1);
    }

    #[test]
    fn posts_req_encodes_sort_r_tag_6() {
        for r in [0, 1, 2] {
            let req = PostsReq {
                common: Common {
                    client_type: 2,
                    client_version: "12.50.0.0".into(),
                    bduss: String::new(),
                },
                kz: 123456789,
                lz: 0,
                r,
                pid: 0,
                with_floor: 1,
                floor_rn: 3,
                rn: 30,
                pn: 1,
            };
            let bytes = req.encode_to_vec();
            let decoded = PostsReq::decode(bytes.as_slice()).unwrap();
            assert_eq!(decoded.kz, 123456789);
            assert_eq!(decoded.r, r);
            if r > 0 {
                // protobuf field 6, wire type 0 (varint) => tag byte (6 << 3) | 0 = 0x30
                assert!(
                    bytes.windows(2).any(|w| w[0] == 0x30 && w[1] == r as u8),
                    "expected tag 6 varint byte pair for r={r}"
                );
            }
        }
    }
}
