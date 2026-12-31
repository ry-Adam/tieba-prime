import type { CommentItem, PostItem, ThreadDetail } from '$lib/types';

export function insertPostInOrder(
  posts: PostItem[],
  newPost: PostItem,
  reverse: boolean,
): PostItem[] {
  return reverse
    ? posts[0]?.floor === 1
      ? [posts[0], newPost, ...posts.slice(1)]
      : [newPost, ...posts]
    : [...posts, newPost];
}

export function applyAppendOptimisticPost(
  detail: ThreadDetail,
  newPost: PostItem,
  reverse: boolean,
): ThreadDetail | null {
  if (detail.posts.some((p) => p.pid === newPost.pid)) return null;
  return {
    ...detail,
    thread: {
      ...detail.thread,
      reply_num: (detail.thread.reply_num || 0) + 1,
    },
    posts: insertPostInOrder(detail.posts, newPost, reverse),
  };
}

export function applyAppendOptimisticComment(
  detail: ThreadDetail,
  targetPid: number,
  newComment: CommentItem,
): { detail: ThreadDetail; updatedFloor: PostItem | null } {
  let updatedFloor: PostItem | null = null;
  const posts = detail.posts.map((p) => {
    if (p.pid !== targetPid) return p;
    const already = p.comments.some((c) => c.cid === newComment.cid);
    const nextComments = already ? p.comments : [...p.comments, newComment];
    updatedFloor = {
      ...p,
      sub_comment_num: Math.max(p.sub_comment_num + (already ? 0 : 1), nextComments.length),
      comments: nextComments,
    };
    return updatedFloor;
  });
  return { detail: { ...detail, posts }, updatedFloor };
}

export function applyRemoveOptimisticComment(
  detail: ThreadDetail,
  targetPid: number,
  tempCid: number,
): { detail: ThreadDetail; updatedFloor: PostItem | null } {
  let updatedFloor: PostItem | null = null;
  const posts = detail.posts.map((p) => {
    if (p.pid !== targetPid) return p;
    const filtered = p.comments.filter((c) => c.cid !== tempCid);
    if (filtered.length === p.comments.length) return p;
    updatedFloor = {
      ...p,
      comments: filtered,
      sub_comment_num: Math.max(0, p.sub_comment_num - 1),
    };
    return updatedFloor;
  });
  return { detail: { ...detail, posts }, updatedFloor };
}

export function applyReplaceOptimisticComment(
  detail: ThreadDetail,
  targetPid: number,
  tempCid: number,
  realCid: number,
): { detail: ThreadDetail; updatedFloor: PostItem | null } | null {
  if (realCid <= 0 || realCid === tempCid) return null;
  let updatedFloor: PostItem | null = null;
  const posts = detail.posts.map((p) => {
    if (p.pid !== targetPid) return p;
    updatedFloor = {
      ...p,
      comments: p.comments.map((c) => (c.cid === tempCid ? { ...c, cid: realCid } : c)),
    };
    return updatedFloor;
  });
  return { detail: { ...detail, posts }, updatedFloor };
}

export function applyRemoveOptimisticPost(detail: ThreadDetail, tempPid: number): ThreadDetail | null {
  const filtered = detail.posts.filter((p) => p.pid !== tempPid);
  if (filtered.length === detail.posts.length) return null;
  return {
    ...detail,
    thread: { ...detail.thread, reply_num: Math.max(0, detail.thread.reply_num - 1) },
    posts: filtered,
  };
}

export function applyReplaceOptimisticPost(
  detail: ThreadDetail,
  tempPid: number,
  realPid: number,
  realFloor: number | null,
): ThreadDetail | null {
  if (realPid <= 0 || realPid === tempPid) return null;
  const posts = detail.posts.map((p) =>
    p.pid === tempPid
      ? { ...p, pid: realPid, floor: realFloor && realFloor > 0 ? realFloor : p.floor }
      : p,
  );
  return { ...detail, posts };
}

export function mergeSyncedReplyPosts(
  freshPosts: PostItem[],
  reverse: boolean,
  optimisticPost: PostItem | null,
  optimisticComment: { pid: number; item: CommentItem } | null,
): PostItem[] {
  let mergedPosts = freshPosts;
  if (optimisticPost) {
    const synced = mergedPosts.some(
      (p) =>
        (optimisticPost.pid > 0 && p.pid === optimisticPost.pid) ||
        (p.content.trim() === optimisticPost.content.trim() &&
          Math.abs(p.create_time - optimisticPost.create_time) <= 120),
    );
    if (!synced) {
      mergedPosts = insertPostInOrder(mergedPosts, optimisticPost, reverse);
    }
  }
  if (optimisticComment) {
    mergedPosts = mergedPosts.map((p) => {
      if (p.pid !== optimisticComment.pid) return p;
      const synced = p.comments.some(
        (c) =>
          (optimisticComment.item.cid > 0 && c.cid === optimisticComment.item.cid) ||
          (c.content.trim() === optimisticComment.item.content.trim() &&
            Math.abs(c.create_time - optimisticComment.item.create_time) <= 120),
      );
      if (synced) return p;
      const nextComments = [...p.comments, optimisticComment.item];
      return {
        ...p,
        sub_comment_num: Math.max(p.sub_comment_num, nextComments.length),
        comments: nextComments,
      };
    });
  }
  return mergedPosts;
}
