/** 后端短链 / 口令远程解析客户端。离线或接口未就绪时由调用方优雅降级。 */
import { post } from './http';

export interface ResolvedLinkResponse {
  kind?: string;
  resolved_url?: string;
  url?: string;
  tid?: number;
  fid?: number;
  pid?: number;
  cid?: number;
  see_lz?: boolean;
  kw?: string;
  fname?: string;
  tab?: string;
  portrait?: string;
  user_name?: string;
  username?: string;
  tieba_uid?: string | number | null;
  uid?: string | number | null;
  topic_name?: string;
  topic_id?: number;
  query?: string;
  qw?: string;
  forum_name?: string;
}

export const linksApi = {
  resolveLink: (input: string) =>
    post<ResolvedLinkResponse>('/api/links/resolve', { input }, 8_000),
};
