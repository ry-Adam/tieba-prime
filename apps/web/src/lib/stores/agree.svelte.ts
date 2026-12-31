import { api } from '../api';
import { formatActionError } from '../utils/error';
import { data } from './data.svelte';
import { ui } from './ui.svelte';

interface Mark {
  agreed: boolean;
  /** 操作时服务端给的点赞数；之后数字变了就以服务端为准 */
  base: number;
  shown: number;
}

export interface AgreeTarget {
  tid: number;
  fid: number;
  /** 列表或详情里服务端给的点赞数 */
  agreeNum: number;
  /** 主楼编号，列表里拿不到时留空 */
  pid?: number | null;
  /** 默认用当前账号 */
  accountId?: string | null;
}

/** 主题帖点赞状态：推荐流、吧内列表、帖子页共用一份，在哪里点都一致；按账号隔开，换号不会串 */
class AgreeStore {
  #marks = $state<Record<string, Mark>>({});
  #busy = $state<Record<string, boolean>>({});

  #key(tid: number, accountId?: string | null): string {
    return `${accountId || data.defaultAccount?.id || 'guest'}:${tid}`;
  }

  isAgreed(tid: number, accountId?: string | null): boolean {
    return this.#marks[this.#key(tid, accountId)]?.agreed ?? false;
  }

  isBusy(tid: number, accountId?: string | null): boolean {
    return this.#busy[this.#key(tid, accountId)] ?? false;
  }

  countOf(tid: number, agreeNum: number, accountId?: string | null): number {
    const mark = this.#marks[this.#key(tid, accountId)];
    return mark && mark.base === agreeNum ? mark.shown : agreeNum;
  }

  /** 先变色变数字，再发请求；失败原样退回 */
  async toggle(target: AgreeTarget): Promise<void> {
    const accountId = target.accountId || data.defaultAccount?.id;
    if (!accountId) {
      ui.toast('请先登录贴吧账号后再点赞', 'info');
      ui.openLogin();
      return;
    }
    const { tid, fid, agreeNum } = target;
    const key = this.#key(tid, accountId);
    if (this.#busy[key]) return;
    const before = this.#marks[key];
    const agreed = before?.agreed ?? false;
    const count = this.countOf(tid, agreeNum, accountId);
    this.#busy[key] = true;
    this.#marks[key] = { agreed: !agreed, base: agreeNum, shown: Math.max(0, count + (agreed ? -1 : 1)) };
    try {
      const res = await api.agreeThread(tid, {
        account_id: accountId,
        fid,
        pid: target.pid ?? null,
        is_comment: false,
        cancel: agreed,
      });
      if (res.agreed === agreed) this.#marks[key] = { agreed, base: agreeNum, shown: count };
    } catch (e) {
      if (before) this.#marks[key] = before;
      else delete this.#marks[key];
      ui.toast(formatActionError(agreed ? '取消点赞失败' : '点赞失败', e), 'danger');
    } finally {
      delete this.#busy[key];
    }
  }
}

export const agree = new AgreeStore();
