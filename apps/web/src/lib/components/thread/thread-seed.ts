import { data } from '$lib/stores/data.svelte';
import { swrCache } from '$lib/stores/swr-cache';
import type { AuthorBrief, Forum, MediaItem, PostItem, ThreadDetail, ThreadSummary, VideoMedia } from '$lib/types';
import { displayName } from '$lib/utils/format';
import { collectOpVideos } from './thread-helpers';

export interface OpDisplayView {
  seedTitle: string;
  seedFname: string;
  seedFid: number;
  seedAgreeNum: number;
  opDisplayAuthor: AuthorBrief | null;
  opDisplayTitle: string;
  opDisplayFname: string;
  opDisplayFid: number;
  opDisplayIsGood: boolean;
  opDisplayIsTop: boolean;
  opDisplayViewNum: number;
  opDisplayReplyNum: number;
  opDisplayTime: number;
  opDisplayText: string;
  opVideos: VideoMedia[];
  opDisplayImages: MediaItem[];
  forumAvatar: string;
  headerFid: number;
  headerFname: string;
}

export function resolveOpDisplay(opts: {
  tid: number;
  tabFid: number | undefined;
  tabTitle: string | undefined;
  detail: ThreadDetail | null;
  opPost: PostItem | null;
  fullReplyNum: number | null;
}): OpDisplayView {
  const { tid, tabFid, tabTitle, detail, opPost, fullReplyNum } = opts;
  const thread = detail?.thread;
  const opAuthor = opPost?.author ?? thread?.author;
  const opTime = opPost?.create_time || thread?.create_time || 0;
  const threadPreview = swrCache.getThreadPreview(tid);
  const seedThread: ThreadSummary | null = data.getThreadSeed(tid);
  const knownForum: Forum | undefined = tabFid ? data.forum(tabFid) : undefined;

  const seedTitle = threadPreview?.title || seedThread?.title || tabTitle || '';
  const seedFname = knownForum?.fname ?? (threadPreview?.fname || seedThread?.fname || '');
  const seedFid = knownForum?.fid ?? (threadPreview?.fid || seedThread?.fid || tabFid || 0);
  const seedAuthorName = threadPreview?.author_name || (seedThread?.author ? displayName(seedThread.author) : '');
  const seedAuthorAvatar = threadPreview?.author_avatar || seedThread?.author?.avatar_url || '';
  const seedAuthorPortrait = threadPreview?.author_portrait || seedThread?.author?.portrait || '';
  const seedExcerpt = threadPreview?.excerpt || seedThread?.snippet || '';
  const seedReplyNum = threadPreview?.reply_num ?? seedThread?.reply_num ?? 0;
  const seedViewNum = threadPreview?.view_num ?? seedThread?.view_num ?? 0;
  const seedAgreeNum = threadPreview?.agree_num ?? seedThread?.agree_num ?? 0;
  const seedCreateTime = threadPreview?.create_time ?? seedThread?.create_time ?? 0;
  const seedIsGood = threadPreview?.is_good ?? seedThread?.is_good ?? false;
  const seedIsTop = threadPreview?.is_top ?? seedThread?.is_top ?? false;
  const seedImages: MediaItem[] = threadPreview?.images?.length ? threadPreview.images : (seedThread?.images ?? []);

  let opDisplayAuthor: AuthorBrief | null = opAuthor ?? null;
  if (!opDisplayAuthor && (seedAuthorName || seedAuthorAvatar || seedAuthorPortrait)) {
    opDisplayAuthor = {
      portrait: seedAuthorPortrait,
      user_id: threadPreview?.author_user_id ?? seedThread?.author?.user_id ?? 0,
      tieba_uid: threadPreview?.author_tieba_uid ?? seedThread?.author?.tieba_uid ?? 0,
      user_name: threadPreview?.author_user_name ?? seedThread?.author?.user_name ?? '',
      nick_name: seedAuthorName,
      avatar_url: seedAuthorAvatar,
      level: threadPreview?.author_level ?? seedThread?.author?.level ?? 0,
      ip_location: threadPreview?.author_ip ?? seedThread?.author?.ip_location ?? '',
      is_bawu: threadPreview?.author_is_bawu ?? seedThread?.author?.is_bawu ?? false,
      local_note: seedThread?.author?.local_note ?? null,
    };
  }

  const opDisplayTitle = thread?.title || seedTitle;
  const opDisplayFname = thread?.fname || seedFname;
  const opDisplayFid = thread?.fid || seedFid;
  const opDisplayIsGood = thread?.is_good ?? seedIsGood;
  const opDisplayIsTop = thread?.is_top ?? seedIsTop;
  const opDisplayViewNum = thread?.view_num ?? seedViewNum;
  const opDisplayReplyNum = fullReplyNum ?? thread?.reply_num ?? seedReplyNum;
  const opDisplayTime = opTime || seedCreateTime;
  const opDisplayText = opPost ? opPost.content : seedExcerpt && seedExcerpt !== opDisplayTitle ? seedExcerpt : '';
  const opVideos = collectOpVideos(detail?.video, opPost?.videos);
  const opDisplayImages: MediaItem[] = opPost
    ? opPost.images?.length
      ? opPost.images
      : thread?.images?.length && !opVideos.length
        ? thread.images
        : []
    : thread?.images?.length
      ? thread.images
      : seedImages;

  const fid = thread?.fid ?? knownForum?.fid ?? seedThread?.fid ?? tabFid ?? 0;
  const fname = thread?.fname ?? knownForum?.fname ?? seedThread?.fname ?? '';
  const managedAvatar = (fid ? data.forum(fid)?.avatar_url : '') || '';
  let forumAvatar = managedAvatar;
  if (!forumAvatar) {
    const signed = data.signForums?.forums.find((f) => (fid && Number(f.fid) === fid) || (fname && f.fname === fname));
    forumAvatar = signed?.avatar || threadPreview?.forum_avatar || (fid ? swrCache.getForumPreview(fid)?.avatar_url : '') || '';
  }
  if (!forumAvatar) {
    forumAvatar = data.recentForums.find((f) => (fid && f.fid === fid) || (fname && f.fname === fname))?.avatar ?? '';
  }

  return {
    seedTitle,
    seedFname,
    seedFid,
    seedAgreeNum,
    opDisplayAuthor,
    opDisplayTitle,
    opDisplayFname,
    opDisplayFid,
    opDisplayIsGood,
    opDisplayIsTop,
    opDisplayViewNum,
    opDisplayReplyNum,
    opDisplayTime,
    opDisplayText,
    opVideos,
    opDisplayImages,
    forumAvatar,
    headerFid: thread?.fid || seedFid,
    headerFname: thread?.fname || seedFname,
  };
}
