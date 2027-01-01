/** 正文贴子链接的标题查询单例；peek 请求不写浏览足迹、不做本地留档 */
import { api } from '$lib/api';
import { createTitleResolver } from './rich-link';

export const linkTitles = createTitleResolver(async (tid) => {
  const detail = await api.thread(tid, { page: 1, lzOnly: false, peek: true });
  return detail.thread?.title ?? '';
});
