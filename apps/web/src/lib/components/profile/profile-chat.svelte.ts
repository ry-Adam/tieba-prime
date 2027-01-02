import { tick } from 'svelte';
import { api, errorText } from '$lib/api';
import { ui } from '$lib/stores/ui.svelte';
import type { Account, PrivateMessageItem, UserCard } from '$lib/types';
import { formatActionError } from '$lib/utils/error';
import { webUrl } from '$lib/utils/links';

export class ProfileDmController {
  open = $state(false);
  messages = $state<PrivateMessageItem[]>([]);
  loading = $state(false);
  error = $state<string | null>(null);
  notice = $state<string | null>(null);
  hasMore = $state(false);
  cursor = 0;
  draft = $state('');
  sending = $state(false);
  pendingMsgIds = $state<Record<number, boolean>>({});
  sendProblem = $state<{ text: string; url: string } | null>(null);
  scrollEl = $state<HTMLElement>();
  inputEl = $state<HTMLTextAreaElement>();

  private seq = 0;
  private optimisticSeq = 0;

  reset(): void {
    this.open = false;
    this.seq += 1;
    this.messages = [];
    this.loading = false;
    this.error = null;
    this.notice = null;
    this.hasMore = false;
    this.cursor = 0;
    this.sendProblem = null;
    this.draft = '';
    this.sending = false;
    this.pendingMsgIds = {};
  }

  openChat(card: UserCard | null, account: Account | null): void {
    if (!account) {
      ui.openLogin();
      return;
    }
    if (!card || card.user_id <= 0) {
      ui.toast('对方资料加载失败，请刷新重试', 'danger');
      return;
    }
    this.open = true;
    this.messages = [];
    this.sendProblem = null;
    void this.load(card, account);
    void tick().then(() => !ui.mobile && this.inputEl?.focus());
  }

  private async scrollToEnd(): Promise<void> {
    await tick();
    if (this.scrollEl) this.scrollEl.scrollTop = this.scrollEl.scrollHeight;
  }

  async load(card: UserCard | null, account: Account | null, older = false): Promise<void> {
    if (!card || card.user_id <= 0 || !account) return;
    const mine = ++this.seq;
    this.loading = true;
    this.error = null;
    try {
      const res = await api.privateMessages(card.user_id, {
        account_id: account.id,
        cursor: older && this.cursor > 0 ? this.cursor : undefined,
      });
      if (mine !== this.seq) return;
      const incoming = res.messages ?? [];
      // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local dedupe Set inside async loader
      const seen = new Set<number>();
      this.messages = [...(older ? incoming : []), ...(older ? this.messages : incoming)].filter((m) =>
        seen.has(m.msg_id) ? false : Boolean(seen.add(m.msg_id)),
      );
      this.hasMore = res.has_more;
      this.cursor = res.next_cursor;
      this.notice = res.limited_notice ?? null;
      if (!older) void this.scrollToEnd();
    } catch (e) {
      if (mine === this.seq) this.error = errorText(e);
    } finally {
      if (mine === this.seq) this.loading = false;
    }
  }

  async send(
    getCard: () => UserCard | null,
    getAccount: () => Account | null,
  ): Promise<void> {
    const card = getCard();
    const account = getAccount();
    const content = this.draft.trim();
    if (!content || this.sending || !card || !account) return;

    const targetUid = card.user_id;
    const targetAccountId = account.id;
    const targetName = card.nick_name || card.user_name || '对方';
    const capturedSeq = this.seq;
    const sameTarget = () =>
      ui.profileQuery !== null &&
      getCard()?.user_id === targetUid &&
      getAccount()?.id === targetAccountId &&
      this.seq === capturedSeq;

    const tempId = -(Date.now() * 100 + ++this.optimisticSeq);
    const optimisticMsg: PrivateMessageItem = {
      msg_id: tempId,
      from_uid: account.user_id,
      is_self: true,
      msg_type: 1,
      kind: 'text',
      content,
      image_url: null,
      media: null,
      created_at: Math.floor(Date.now() / 1000),
    };
    this.draft = '';
    this.sendProblem = null;
    this.sending = true;
    this.messages = [...this.messages, optimisticMsg];
    this.pendingMsgIds = { ...this.pendingMsgIds, [tempId]: true };
    void this.scrollToEnd();
    try {
      const res = await api.sendPrivateMessage({
        chat_uid: targetUid,
        content,
        account_id: targetAccountId,
      });
      if (!sameTarget()) {
        if (res.degraded || !res.sent) {
          const reason = res.reason || '这条私信没有发出去，可以在网页里继续发送。';
          ui.toast(`发给 ${targetName} 的私信未能发出：${reason}`, 'danger');
        } else {
          ui.toast(`发给 ${targetName} 的私信已发送`, 'success');
        }
        return;
      }
      if (res.degraded || !res.sent) {
        const reason = res.reason || '这条私信没有发出去，可以在网页里继续发送。';
        this.messages = this.messages.filter((m) => m.msg_id !== tempId);
        if (!this.draft.trim()) this.draft = content;
        this.sendProblem = { text: reason, url: res.fallback_url || webUrl.privateMsg };
        ui.toast(reason, 'danger');
        return;
      }
      const nextId = res.msg_id ?? Math.abs(tempId);
      const nextAt = res.created_at ?? optimisticMsg.created_at;
      this.messages = this.messages.map((m) =>
        m.msg_id === tempId ? { ...m, msg_id: nextId, created_at: nextAt } : m,
      );
      void this.scrollToEnd();
    } catch (e) {
      const errMsg = formatActionError('发送失败', e);
      if (!sameTarget()) {
        if (errMsg) ui.toast(`发给 ${targetName} 的${errMsg}`, 'danger');
        return;
      }
      this.messages = this.messages.filter((m) => m.msg_id !== tempId);
      if (!this.draft.trim()) this.draft = content;
      this.sendProblem = { text: errMsg, url: webUrl.privateMsg };
      if (errMsg) ui.toast(errMsg, 'danger');
    } finally {
      if (sameTarget()) {
        const nextPending = { ...this.pendingMsgIds };
        delete nextPending[tempId];
        this.pendingMsgIds = nextPending;
        this.sending = false;
      }
    }
  }
}
