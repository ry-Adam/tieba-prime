import { parseAssistantThinking } from '$lib/utils/assistant-thinking';
import { api, errorText, type AssistantImageInputPayload } from '../api';
import type { RpChatMessage, RpTriggeredLoreItem } from '../api/assistant-rp';
import { humanToolLabel } from '../components/assistant/toolLabels';
import { desktop } from '../desktop-bridge';
import type {
  AssistantChatMessage,
  AssistantConfig,
  AssistantMemoryCategory,
  AssistantMemoryItem,
  AssistantReplyLength,
  AssistantSessionSummary,
  AssistantToolStep,
  AssistantUserProfile,
  JsonValue,
} from '../types';
import { newId } from '../utils/format';
import { loadScopedPref, saveScopedPref } from '../utils/storage';
import { assistantRp } from './assistant-rp.svelte';
import { data } from './data.svelte';
import { swrCache } from './swr-cache';
import { ui } from './ui.svelte';
import { workspace, type WebTab } from './workspace.svelte';

/** 非流式回退接口一次性返回整段回复，这里逐字铺开，长回复也在 1.5 秒内完成 */
const REVEAL_MS = 1500;

export type UiAssistantMessage = Omit<AssistantChatMessage, 'triggered_lore'> & {
  attachments?: AssistantImageInputPayload[];
  swipes?: string[];
  swipe_index?: number;
  triggered_lore?: RpTriggeredLoreItem[];
  character_id?: string | null;
  is_greeting?: boolean;
};

function canParseUrl(raw: string): boolean {
  try {
    new URL(raw);
    return true;
  } catch {
    return false;
  }
}

function toolText(name: string, label?: string | null): string {
  return humanToolLabel(name, label);
}

const SESSION_KEY = 'assistant.session';
const SESSION_LEGACY_KEYS = ['tp.assistant.session'] as const;

class AssistantStore {
  #scope = swrCache.scope;
  sessionId = $state<string | null>(loadScopedPref<string | null>(swrCache.scope, SESSION_KEY, null, SESSION_LEGACY_KEYS));
  messages = $state<UiAssistantMessage[]>([]);
  sending = $state(false);
  error = $state<string | null>(null);
  /** 正在铺开的消息与已显示字数 */
  revealing = $state<{ id: string; length: number } | null>(null);
  /** 流式回复中正在执行的工具提示 */
  activeTool = $state<string | null>(null);
  /** 正在流式接收回复的消息编号 */
  streamingId = $state<string | null>(null);
  /** 历史对话列表 */
  sessions = $state<AssistantSessionSummary[]>([]);
  sessionsLoading = $state(false);
  /** 长期记忆与动态用户侧写 */
  memories = $state<AssistantMemoryItem[]>([]);
  memoriesLoading = $state(false);
  userProfile = $state<AssistantUserProfile | null>(null);
  profileRebuilding = $state(false);
  assistantConfig = $state<AssistantConfig | null>(null);
  answering = $state<string | null>(null);
  #loadedFor: string | null = null;
  #last: { message: string; material: JsonValue | null; images: AssistantImageInputPayload[] } | null = null;
  /** 用户同意过让助手看的网页，换了网址要重新问 */
  #webAllowed = new Set<string>();
  #turn = 0;
  #pendingUserId: string | null = null;
  #memoryLoadSeq = 0;
  #streamAbort: AbortController | null = null;

  constructor() {
    swrCache.onScopeChange((scope) => this.setAccountScope(scope));
  }
  memorySettingsBusy = $state(false);
  #sessionBusy = $state<Record<string, boolean>>({});
  #memoryBusy = $state<Record<string, boolean>>({});

  isSessionBusy(sessionId: string): boolean {
    return Boolean(this.#sessionBusy[sessionId]);
  }

  isMemoryBusy(memoryId: string): boolean {
    return Boolean(this.#memoryBusy[memoryId]);
  }

  #abortStream(): void {
    if (this.#streamAbort) {
      this.#streamAbort.abort();
      this.#streamAbort = null;
    }
  }

  stop(): void {
    if (!this.sending && !this.#streamAbort) return;
    this.#abortStream();
    this.#turn += 1;
    this.sending = false;
    this.activeTool = null;
    if (this.streamingId) {
      const sid = this.streamingId;
      const target = this.messages.find((m) => m.id === sid);
      if (target) {
        if (!target.content && !target.thinking && !target.confirm_cards.length && !target.tool_steps.length) {
          this.messages = this.messages.filter((m) => m.id !== sid);
        } else {
          target.tool_steps = target.tool_steps.map((s) =>
            s.status === 'running' ? { ...s, status: 'error' as const, summary: s.summary || '已停止' } : s,
          );
        }
      }
      this.streamingId = null;
    }
    this.error = null;
  }

  setAccountScope(scope: string): void {
    const next = scope || 'guest';
    if (next === this.#scope) return;
    this.#clear();
    this.#scope = next;
    this.#memoryLoadSeq += 1;
    this.sessions = [];
    this.memories = [];
    this.userProfile = null;
    this.sessionId = loadScopedPref<string | null>(next, SESSION_KEY, null, SESSION_LEGACY_KEYS);
  }

  async restore(): Promise<void> {
    if (!this.sessionId || this.#loadedFor === this.sessionId || this.sending) return;
    const id = this.sessionId;
    this.#loadedFor = id;
    try {
      const messages = await api.assistantMessages(id);
      if (this.sessionId === id && !this.messages.length) this.messages = messages;
    } catch {
      // 旧对话已不在，当作新对话开始
      if (this.sessionId === id && !this.messages.length) this.sessionId = null;
    }
  }

  startOver(): void {
    this.#clear();
    this.sessionId = null;
    assistantRp.preserveSelectionForNewSession();
    saveScopedPref(this.#scope, SESSION_KEY, null);
  }

  /** 登录过期只收起内容，重新登录后还能接着聊；退出或换服务器则彻底清空 */
  endSession(leaving: boolean): void {
    if (leaving) this.startOver();
    else this.#clear();
    this.answering = null;
    this.#webAllowed.clear();
  }

  #clear(): void {
    this.#abortStream();
    this.#turn += 1;
    this.#loadedFor = null;
    this.#last = null;
    this.messages = [];
    this.error = null;
    this.sending = false;
    this.revealing = null;
    this.activeTool = null;
    this.streamingId = null;
  }

  /**
   * 网页内容按「内嵌网页」权限决定给不给：直接执行时带上，需确认时先问，禁止或还不知道权限时一律不带。
   * 地址里的参数可能带登录信息，只保留到路径。
   */
  async #webContext(tab: WebTab): Promise<{ [key: string]: JsonValue }> {
    if (!data.assistant.loaded) await data.assistant.load();
    const policy = data.assistant.value?.permissions.embedded_browser;
    if (policy !== 'direct' && policy !== 'confirm') return {};
    const parsed = canParseUrl(tab.url) ? new URL(tab.url) : null;
    if (policy === 'confirm') {
      const key = `${tab.webId} ${tab.url}`;
      if (!this.#webAllowed.has(key)) {
        const { ok } = await ui.ask({
          title: '让助手看这个网页吗？',
          body: `「${tab.title}」的标题、地址和正文摘要会随这次提问发给模型。不同意也能继续提问，只是助手看不到网页内容。`,
          okLabel: '让它看',
        });
        if (!ok) return {};
        this.#webAllowed.add(key);
      }
    }
    const summary = await desktop.summary(tab.webId).catch(() => null);
    return {
      title: tab.title,
      ...(parsed ? { url: parsed.origin + parsed.pathname } : {}),
      ...(summary ? { text_excerpt: summary.textExcerpt } : {}),
    };
  }

  /** 告诉助手用户正在看什么 */
  async #context(): Promise<{ [key: string]: JsonValue }> {
    const tab = workspace.active;
    const profile = ui.profileQuery !== null ? ui.activeProfile : null;
    if (profile) {
      const context: { [key: string]: JsonValue } = {
        page: 'user_profile',
        title: profile.display_name,
        profile: {
          query: profile.query,
          portrait: profile.portrait,
          ...(profile.user_id ? { user_id: profile.user_id } : {}),
          ...(profile.user_name ? { user_name: profile.user_name } : {}),
          ...(profile.nick_name ? { nick_name: profile.nick_name } : {}),
          display_name: profile.display_name,
          ...(profile.tb_age ? { tb_age: profile.tb_age } : {}),
          ...(profile.ip_location ? { ip_location: profile.ip_location } : {}),
          is_self: profile.is_self,
        },
      };
      if (tab.kind === 'forum') Object.assign(context, { fid: tab.fid, fname: data.forum(tab.fid)?.fname ?? tab.title });
      if (tab.kind === 'thread') Object.assign(context, { tid: tab.tid, fid: tab.fid ?? null });
      return context;
    }
    if (tab.kind === 'web') return { page: 'web', ...(await this.#webContext(tab)) };
    const context: { [key: string]: JsonValue } = { page: tab.kind, title: tab.title };
    if (tab.kind === 'forum') Object.assign(context, { fid: tab.fid, fname: data.forum(tab.fid)?.fname ?? tab.title });
    if (tab.kind === 'thread') Object.assign(context, { tid: tab.tid, fid: tab.fid ?? null });
    if (tab.kind === 'page') {
      context.page = tab.page;
      if (tab.page === 'mine') {
        const me = data.defaultAccount;
        if (me) {
          context.current_account = {
            portrait: me.portrait ?? '',
            ...(me.user_name ? { user_name: me.user_name } : {}),
            ...(me.nick_name ? { nick_name: me.nick_name } : {}),
            display_name: me.nick_name || me.user_name || me.label || '当前登录账号',
          };
        }
      }
    }
    return context;
  }

  async send(
    text: string,
    material: JsonValue | null = null,
    images: AssistantImageInputPayload[] = [],
  ): Promise<void> {
    const trimmed = text.trim();
    if ((!trimmed && images.length === 0) || this.sending) return;
    const message = trimmed || '请帮我看看这些图片';
    const attachments = images.slice(0, 4);
    this.#last = { message, material, images: attachments };
    const userMsgId = newId();
    this.messages = [
      ...this.messages,
      {
        id: userMsgId,
        session_id: this.sessionId ?? '',
        role: 'user',
        content: message,
        thinking: null,
        confirm_cards: [],
        deep_links: [],
        tool_steps: [],
        ...(attachments.length > 0 ? { attachments } : {}),
        created_at: new Date().toISOString(),
      },
    ];
    this.#pendingUserId = userMsgId;
    await this.#request();
  }

  retry(): void {
    if (this.#last && !this.sending) void this.#request();
  }

  /** 对最后一条助手回复一键重新生成 */
  async regenerateLast(): Promise<void> {
    if (this.sending) return;
    let lastUserIdx = -1;
    for (let i = this.messages.length - 1; i >= 0; i -= 1) {
      if (this.messages[i].role === 'user') {
        lastUserIdx = i;
        break;
      }
    }
    if (lastUserIdx < 0) return;

    const userMsg = this.messages[lastUserIdx];
    const material = this.#last?.message === userMsg.content ? this.#last.material : null;
    const images = userMsg.attachments?.length
      ? userMsg.attachments
      : this.#last?.message === userMsg.content
        ? this.#last.images
        : [];

    // 仅移除最后一条用户提问之后的助手回复，保留原用户气泡再重新请求
    this.messages = this.messages.slice(0, lastUserIdx + 1);
    this.#last = { message: userMsg.content, material, images };
    await this.#request();
  }

  async #request(): Promise<void> {
    if (!this.#last) return;
    const { message, material, images } = this.#last;
    this.#abortStream();
    const abortController = new AbortController();
    this.#streamAbort = abortController;
    const turn = ++this.#turn;
    this.sending = true;
    this.error = null;
    this.activeTool = null;
    this.streamingId = null;

    let placeholderId: string | null = null;
    const ensurePlaceholder = (): UiAssistantMessage => {
      if (placeholderId) {
        const found = this.messages.find((m) => m.id === placeholderId);
        if (found) return found;
      }
      const id = newId();
      placeholderId = id;
      this.streamingId = id;
      this.messages = [
        ...this.messages,
        {
          id,
          session_id: this.sessionId ?? '',
          role: 'assistant',
          content: '',
          thinking: null,
          confirm_cards: [],
          deep_links: [],
          tool_steps: [],
          created_at: new Date().toISOString(),
        },
      ];
      return this.messages[this.messages.length - 1];
    };

    try {
      const context = await this.#context();
      if (turn !== this.#turn) return;
      if (material !== null) context.material = material;

      const sessionId = await assistantRp.prepareSession(this.sessionId);
      if (turn !== this.#turn) return;
      const payload = {
        session_id: sessionId,
        message,
        context,
        ...(images.length > 0 ? { images } : {}),
      };

      let streamFailed: string | null = null;
      const mode = await api.chatStream(payload, (ev) => {
          if (turn !== this.#turn) return;
          switch (ev.type) {
            case 'thinking_delta': {
              const target = ensurePlaceholder();
              target.thinking = (target.thinking ?? '') + ev.delta;
              break;
            }
            case 'content_delta': {
              const target = ensurePlaceholder();
              target.content += ev.delta;
              break;
            }
            case 'tool_start': {
              const label = toolText(ev.name, ev.label);
              this.activeTool = label;
              const target = ensurePlaceholder();
              const step: AssistantToolStep = {
                tool_name: ev.name,
                label,
                summary: '',
                ok: true,
                status: 'running',
                ...(ev.input_summary ? { input_summary: ev.input_summary } : {}),
              };
              target.tool_steps = [...target.tool_steps, step];
              break;
            }
            case 'tool_done': {
              const target = ensurePlaceholder();
              const ok = ev.ok !== false;
              const nextStatus = ev.status || (ok ? 'done' : 'error');
              const label = toolText(ev.name, ev.label);
              const idx = [...target.tool_steps].findLastIndex(
                (s) => s.tool_name === ev.name && s.status === 'running',
              );
              const prev = idx >= 0 ? target.tool_steps[idx] : null;
              const updated: AssistantToolStep = {
                tool_name: ev.name,
                label: prev?.label || label,
                summary: ev.summary ?? ev.output_summary ?? prev?.summary ?? '',
                ok,
                status: nextStatus,
                ...(ev.input_summary ?? prev?.input_summary
                  ? { input_summary: ev.input_summary ?? prev?.input_summary }
                  : {}),
                ...(ev.output_summary ? { output_summary: ev.output_summary } : {}),
                ...(typeof ev.duration_ms === 'number' ? { duration_ms: BigInt(Math.round(ev.duration_ms)) } : {}),
                ...(ev.error ? { error: ev.error } : {}),
              };
              if (idx >= 0) {
                target.tool_steps = target.tool_steps.map((s, i) => (i === idx ? updated : s));
              } else {
                target.tool_steps = [...target.tool_steps, updated];
              }
              const stillRunning = [...target.tool_steps].reverse().find((s) => s.status === 'running');
              this.activeTool = stillRunning ? stillRunning.label : null;
              break;
            }
            case 'confirm_card': {
              const target = ensurePlaceholder();
              if (!target.confirm_cards.some((c) => c.token === ev.card.token)) {
                target.confirm_cards.push(ev.card);
              }
              break;
            }
            case 'done': {
              this.activeTool = null;
              const sid = ev.session_id || ev.message?.session_id || this.sessionId;
              if (sid) {
                this.sessionId = sid;
                this.#loadedFor = sid;
                saveScopedPref(this.#scope, SESSION_KEY, sid);
              }
              const pendingUid = this.#pendingUserId;
              this.#pendingUserId = null;
              if (pendingUid && ev.user_message_id) {
                const serverUid = ev.user_message_id;
                this.messages = this.messages.map((m) =>
                  m.id === pendingUid
                    ? { ...m, id: serverUid, session_id: sid ?? m.session_id }
                    : m,
                );
              }
              if (ev.message) {
                if (placeholderId) {
                  this.messages = this.messages.map((m) => (m.id === placeholderId ? ev.message! : m));
                } else {
                  this.messages = [...this.messages, ev.message];
                }
                placeholderId = ev.message.id;
              } else if (placeholderId && ev.deep_links?.length) {
                const target = ensurePlaceholder();
                target.deep_links = ev.deep_links;
              }
              if (placeholderId && sid) {
                const target = this.messages.find((m) => m.id === placeholderId);
                if (target) target.session_id = sid;
              }
              break;
            }
            case 'error': {
              this.activeTool = null;
              streamFailed = ev.error;
              break;
            }
          }
        },
        abortController.signal,
      );
      if (turn !== this.#turn) return;
      if (mode === 'streamed') {
        if (streamFailed) {
          if (placeholderId) {
            const p = this.messages.find((m) => m.id === placeholderId);
            if (p && !p.content && !p.thinking && !p.confirm_cards.length && !p.tool_steps.length) {
              this.messages = this.messages.filter((m) => m.id !== placeholderId);
            }
          }
          this.error = streamFailed;
        }
        return;
      }

      // 服务端未提供流式接口时平滑回退到一次性返回
      const reply = await api.chat(payload);
      if (turn !== this.#turn) return;
      this.sessionId = reply.session_id;
      this.#loadedFor = reply.session_id;
      saveScopedPref(this.#scope, SESSION_KEY, reply.session_id);
      this.messages = [...this.messages, reply];
      this.sending = false;
      this.#reveal(reply);
    } catch (error) {
      if (turn === this.#turn) {
        if (placeholderId) {
          const p = this.messages.find((m) => m.id === placeholderId);
          if (p && !p.content && !p.thinking && !p.confirm_cards.length) {
            this.messages = this.messages.filter((m) => m.id !== placeholderId);
          }
        }
        this.error = errorText(error);
      }
    } finally {
      if (this.#streamAbort === abortController) this.#streamAbort = null;
      if (turn === this.#turn) {
        this.sending = false;
        this.activeTool = null;
        this.streamingId = null;
        void this.loadSessions();
      }
    }
  }

  async loadSessions(): Promise<void> {
    if (this.sessionsLoading) return;
    this.sessionsLoading = true;
    try {
      this.sessions = await api.assistantSessions(100);
    } catch {
      // 静默忽略列表刷新失败
    } finally {
      this.sessionsLoading = false;
    }
  }

  async switchSession(sessionId: string): Promise<void> {
    if (!sessionId || sessionId === this.sessionId) return;
    this.#abortStream();
    const turn = ++this.#turn;
    this.sending = false;
    this.activeTool = null;
    this.streamingId = null;
    this.error = null;
    this.sessionId = sessionId;
    this.#loadedFor = sessionId;
    saveScopedPref(this.#scope, SESSION_KEY, sessionId);
    try {
      const next = await api.assistantMessages(sessionId);
      if (turn !== this.#turn || this.sessionId !== sessionId) return;
      this.messages = next;
    } catch (e) {
      if (turn !== this.#turn || this.sessionId !== sessionId) return;
      this.error = errorText(e);
    }
  }

  async renameSession(sessionId: string, title: string): Promise<boolean> {
    const trimmed = title.trim();
    if (!trimmed || this.#sessionBusy[sessionId]) return false;
    this.#sessionBusy = { ...this.#sessionBusy, [sessionId]: true };
    try {
      await api.renameAssistantSession(sessionId, { title: trimmed });
      this.sessions = this.sessions.map((s) => (s.session_id === sessionId ? { ...s, title: trimmed } : s));
      ui.toast('对话已重命名', 'success');
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      const next = { ...this.#sessionBusy };
      delete next[sessionId];
      this.#sessionBusy = next;
    }
  }

  async deleteSession(sessionId: string): Promise<boolean> {
    if (this.#sessionBusy[sessionId]) return false;
    this.#sessionBusy = { ...this.#sessionBusy, [sessionId]: true };
    try {
      await api.deleteAssistantSession(sessionId);
      this.sessions = this.sessions.filter((s) => s.session_id !== sessionId);
      if (this.sessionId === sessionId) {
        this.startOver();
      }
      ui.toast('对话已删除', 'success');
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      const next = { ...this.#sessionBusy };
      delete next[sessionId];
      this.#sessionBusy = next;
    }
  }

  async loadMemoryPanel(): Promise<void> {
    const mine = ++this.#memoryLoadSeq;
    const scope = this.#scope;
    this.memoriesLoading = true;
    try {
      const [cfg, mems, prof] = await Promise.all([
        api.assistantConfig(),
        api.assistantMemories(),
        api.assistantProfile(),
      ]);
      if (mine !== this.#memoryLoadSeq || scope !== this.#scope) return;
      this.assistantConfig = cfg;
      this.memories = mems;
      this.userProfile = prof;
    } catch (e) {
      if (mine !== this.#memoryLoadSeq || scope !== this.#scope) return;
      ui.toast(errorText(e), 'danger');
    } finally {
      if (mine === this.#memoryLoadSeq) this.memoriesLoading = false;
    }
  }

  async updateMemorySettings(patch: { memory_enabled?: boolean; cross_chat_recall_enabled?: boolean }): Promise<void> {
    if (this.memorySettingsBusy) return;
    this.memorySettingsBusy = true;
    try {
      const current = this.assistantConfig ?? data.assistant.value ?? (await api.assistantConfig());
      const next: AssistantConfig = {
        ...current,
        memory_enabled: patch.memory_enabled ?? current.memory_enabled ?? true,
        cross_chat_recall_enabled: patch.cross_chat_recall_enabled ?? current.cross_chat_recall_enabled ?? true,
      };
      const saved = await api.saveAssistantConfig(next);
      this.assistantConfig = saved;
      data.assistant.value = saved;
      ui.toast('设置已保存', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      this.memorySettingsBusy = false;
    }
  }

  get replyLength(): AssistantReplyLength {
    return this.assistantConfig?.reply_length ?? data.assistant.value?.reply_length ?? 'short';
  }

  async setReplyLength(replyLength: AssistantReplyLength) {
    if (this.replyLength === replyLength) return;
    const prevAssistant = this.assistantConfig;
    const prevData = data.assistant.value;
    try {
      const current = this.assistantConfig ?? data.assistant.value ?? (await api.assistantConfig());
      const next: AssistantConfig = { ...current, reply_length: replyLength };
      this.assistantConfig = next;
      if (data.assistant.value) data.assistant.value = next;
      const saved = await api.saveAssistantConfig(next);
      this.assistantConfig = saved;
      data.assistant.value = saved;
    } catch (e) {
      this.assistantConfig = prevAssistant;
      data.assistant.value = prevData;
      ui.toast(errorText(e), 'danger');
    }
  }

  async addMemory(category: AssistantMemoryCategory, content: string): Promise<boolean> {
    const trimmed = content.trim();
    if (!trimmed) return false;
    try {
      const created = await api.createAssistantMemory({ category, content: trimmed });
      this.memories = [created, ...this.memories];
      if (this.userProfile) {
        this.userProfile = { ...this.userProfile, memory_count: this.memories.filter((m) => m.enabled).length };
      }
      ui.toast('记忆已保存', 'success');
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    }
  }

  async toggleMemory(id: string, enabled: boolean): Promise<void> {
    if (this.#memoryBusy[id]) return;
    this.#memoryBusy = { ...this.#memoryBusy, [id]: true };
    try {
      const updated = await api.updateAssistantMemory(id, {
        category: null,
        content: null,
        enabled,
      });
      this.memories = this.memories.map((m) => (m.id === id ? updated : m));
      if (this.userProfile) {
        this.userProfile = { ...this.userProfile, memory_count: this.memories.filter((m) => m.enabled).length };
      }
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      const next = { ...this.#memoryBusy };
      delete next[id];
      this.#memoryBusy = next;
    }
  }

  async removeMemory(id: string): Promise<void> {
    if (this.#memoryBusy[id]) return;
    this.#memoryBusy = { ...this.#memoryBusy, [id]: true };
    try {
      await api.deleteAssistantMemory(id);
      this.memories = this.memories.filter((m) => m.id !== id);
      if (this.userProfile) {
        this.userProfile = { ...this.userProfile, memory_count: this.memories.filter((m) => m.enabled).length };
      }
      ui.toast('记忆已删除', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      const next = { ...this.#memoryBusy };
      delete next[id];
      this.#memoryBusy = next;
    }
  }

  async saveUserProfile(summary: string): Promise<boolean> {
    try {
      this.userProfile = await api.saveAssistantProfile({ summary });
      ui.toast('侧写已保存', 'success');
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    }
  }

  async rebuildUserProfile(): Promise<void> {
    if (this.profileRebuilding) return;
    this.profileRebuilding = true;
    try {
      this.userProfile = await api.rebuildAssistantProfile();
      ui.toast('侧写已更新', 'success');
    } catch (e) {
      ui.toast(errorText(e), 'danger');
    } finally {
      this.profileRebuilding = false;
    }
  }

  #reveal(message: AssistantChatMessage): void {
    const total = parseAssistantThinking(message.content).content.length;
    if (!total || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const duration = Math.min(REVEAL_MS, total * 18);
    const start = performance.now();
    this.revealing = { id: message.id, length: 0 };
    const tick = (now: number) => {
      if (this.revealing?.id !== message.id) return;
      const length = Math.ceil((total * (now - start)) / duration);
      if (length >= total) this.revealing = null;
      else {
        this.revealing.length = Math.max(0, length);
        requestAnimationFrame(tick);
      }
    };
    requestAnimationFrame(tick);
  }

  async answer(token: string, approve: boolean, excludedTargets?: string[]): Promise<void> {
    const card = this.messages.flatMap((m) => m.confirm_cards).find((c) => c.token === token);
    if (!card || this.answering) return;
    this.answering = token;
    try {
      const excluded = approve && excludedTargets?.length ? excludedTargets : undefined;
      const { ok } = await api.answerCard(token, approve, excluded);
      card.status = approve ? (ok ? 'confirmed' : 'failed') : 'cancelled';
      if (approve) ui.toast(ok ? `${card.title}：已完成` : `${card.title}：执行失败`, ok ? 'success' : 'danger');
      if (approve && ok) this.#refresh(card.domain, card.action_name);
    } catch (error) {
      ui.toast(errorText(error), 'danger');
    } finally {
      this.answering = null;
    }
  }

  /** 助手改过的数据，让对应页面下次看到新的 */
  #refresh(domain: string, actionName?: string): void {
    const touched = {
      loop_ban_write: [data.loops],
      rule_management: [data.presets, data.lore, data.cleaners],
      notification_config: [data.channels, data.routes],
      moderation_write:
        actionName === 'create_batch_loop_ban' ? [data.jobs, data.reviews, data.loops] : [data.jobs, data.reviews],
    }[domain];
    touched?.forEach((resource) => {
      if (resource.loaded) void resource.load();
    });
  }

  /** 应用角色开场白到当前会话 */
  async applyCharacterGreeting(characterId: string, swipeIndex?: number): Promise<boolean> {
    if (!characterId) return false;
    const turn = this.#turn;
    try {
      const sid = await assistantRp.prepareSession(this.sessionId);
      if (this.#turn !== turn) return false;
      const res = await api.rp.applyGreeting(sid, {
        character_id: characterId,
        swipe_index: swipeIndex,
      });
      if (this.#turn !== turn) return false;
      this.sessionId = res.session_id;
      this.#loadedFor = res.session_id;
      saveScopedPref(this.#scope, SESSION_KEY, res.session_id);
      const msg = res.message as RpChatMessage;
      const idx = this.messages.findIndex((m) => m.id === msg.id);
      if (idx >= 0) {
        this.messages = this.messages.map((m, i) => (i === idx ? { ...m, ...msg } : m));
      } else {
        this.messages = [...this.messages, msg];
      }
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    }
  }

  /** 编辑单条消息 */
  async editMessage(messageId: string, content: string): Promise<boolean> {
    const trimmed = content.trim();
    if (!trimmed) return false;
    const sid = this.sessionId;
    if (!sid) {
      this.messages = this.messages.map((m) => (m.id === messageId ? { ...m, content: trimmed } : m));
      return true;
    }
    try {
      const updated = await api.rp.patchMessage(sid, messageId, { content: trimmed });
      this.messages = this.messages.map((m) => (m.id === messageId ? { ...m, ...updated } : m));
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    }
  }

  /** 切换单条消息的备选版本（Swipe） */
  async swipeMessage(messageId: string, swipeIndex: number): Promise<boolean> {
    const target = this.messages.find((m) => m.id === messageId);
    if (!target) return false;
    if (target.is_greeting && target.character_id) {
      return this.applyCharacterGreeting(target.character_id, swipeIndex);
    }
    const sid = this.sessionId;
    if (!sid) return false;
    try {
      const updated = await api.rp.patchMessage(sid, messageId, { swipe_index: swipeIndex });
      this.messages = this.messages.map((m) => (m.id === messageId ? { ...m, ...updated } : m));
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    }
  }

  /** 删除单条消息，或同时截断后续对话 */
  async deleteMessage(messageId: string, truncateAfter = false): Promise<boolean> {
    const sid = this.sessionId;
    const cutIdx = this.messages.findIndex((m) => m.id === messageId);
    if (cutIdx < 0) return false;
    if (!sid) {
      this.messages = truncateAfter
        ? this.messages.slice(0, cutIdx)
        : this.messages.filter((m) => m.id !== messageId);
      return true;
    }
    try {
      await api.rp.deleteMessage(sid, messageId, truncateAfter);
      this.messages = truncateAfter
        ? this.messages.slice(0, cutIdx)
        : this.messages.filter((m) => m.id !== messageId);
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    }
  }

  /** 重生成指定助手回复（新增一个 Swipe 分支） */
  async regenerateMessage(messageId: string): Promise<void> {
    if (this.sending) return;
    const sid = this.sessionId;
    const target = this.messages.find((m) => m.id === messageId && m.role === 'assistant');
    if (!target) return;
    if (!sid) {
      await this.regenerateLast();
      return;
    }

    const prevContent = target.content;
    const prevThinking = target.thinking ?? '';
    const prevSwipes = Array.isArray(target.swipes) && target.swipes.length > 0 ? [...target.swipes] : [prevContent];
    const turn = ++this.#turn;
    const abortController = new AbortController();
    this.#streamAbort = abortController;
    this.sending = true;
    this.error = null;
    this.activeTool = null;
    this.streamingId = messageId;

    let streamFailed: string | null = null;
    let draftContent = '';
    let draftThinking = '';
    this.messages = this.messages.map((m) =>
      m.id === messageId ? { ...m, content: '', thinking: '', tool_steps: [] } : m,
    );

    try {
      const mode = await api.rp.regenerateMessageStream(
        sid,
        messageId,
        this.#last?.material ?? null,
        (ev) => {
          if (turn !== this.#turn) return;
          switch (ev.type) {
            case 'thinking_delta':
              draftThinking += ev.delta;
              this.messages = this.messages.map((m) =>
                m.id === messageId ? { ...m, thinking: draftThinking } : m,
              );
              break;
            case 'content_delta':
              draftContent += ev.delta;
              this.messages = this.messages.map((m) =>
                m.id === messageId ? { ...m, content: draftContent } : m,
              );
              break;
            case 'tool_start':
              this.activeTool = toolText(ev.name, ev.label);
              break;
            case 'tool_done':
              this.activeTool = null;
              break;
            case 'done': {
              this.activeTool = null;
              const finalMsg = ev.message as RpChatMessage | undefined;
              if (finalMsg) {
                this.messages = this.messages.map((m) =>
                  m.id === messageId ? { ...m, ...finalMsg } : m,
                );
              } else {
                const nextSwipes = [...prevSwipes, draftContent];
                this.messages = this.messages.map((m) =>
                  m.id === messageId
                    ? { ...m, content: draftContent, swipes: nextSwipes, swipe_index: nextSwipes.length - 1 }
                    : m,
                );
              }
              break;
            }
            case 'error':
              this.activeTool = null;
              streamFailed = ev.error;
              break;
          }
        },
        abortController.signal,
      );
      if (turn !== this.#turn) return;
      if (mode === 'fallback') {
        this.messages = this.messages.map((m) =>
          m.id === messageId ? { ...m, content: prevContent, thinking: prevThinking } : m,
        );
        this.sending = false;
        this.streamingId = null;
        await this.regenerateLast();
        return;
      }
      if (streamFailed) {
        this.error = streamFailed;
        if (!draftContent) {
          this.messages = this.messages.map((m) =>
            m.id === messageId ? { ...m, content: prevContent, thinking: prevThinking } : m,
          );
        }
      }
    } catch (e) {
      if (turn === this.#turn) {
        this.error = errorText(e);
        this.messages = this.messages.map((m) =>
          m.id === messageId ? { ...m, content: prevContent, thinking: prevThinking } : m,
        );
      }
    } finally {
      if (this.#streamAbort === abortController) this.#streamAbort = null;
      if (turn === this.#turn) {
        this.sending = false;
        this.activeTool = null;
        this.streamingId = null;
      }
    }
  }
}

export const assistant = new AssistantStore();
