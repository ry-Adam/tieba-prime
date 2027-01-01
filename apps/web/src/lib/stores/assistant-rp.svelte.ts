import { api, errorText } from '../api';
import type {
  AssistantSessionRpState,
  RpCharacterCard,
  RpLoreEntry,
  RpLorePackSummary,
  RpOverview,
  RpPreset,
  RpPromptPreview,
  RpTextCleaner,
  RpUserPersona,
} from '../api/assistant-rp';
import { presetContextEnabled, presetToolsEnabled, scopeRpCleaners } from '../components/ai/rp-display';
import type { JsonValue } from '../types';
import { newId } from '../utils/format';
import { data } from './data.svelte';
import { loadScopedPref, saveScopedPref } from '../utils/storage';
import { upsert } from './resource.svelte';
import { swrCache } from './swr-cache';
import { ui } from './ui.svelte';

const LAST_CHARACTER_KEY = 'assistant_rp_last_character_v1';

class AssistantRpStore {
  loaded = $state(false);
  loading = $state(false);
  busy = $state(false);
  error = $state<string | null>(null);

  characters = $state<RpCharacterCard[]>([]);
  personas = $state<RpUserPersona[]>([]);
  presets = $state<RpPreset[]>([]);
  lorePacks = $state<RpLorePackSummary[]>([]);
  loreEntries = $state<RpLoreEntry[]>([]);
  cleaners = $state<RpTextCleaner[]>([]);
  defaultPresetId = $state('');

  /** 各会话绑定的角色/人设/预设/世界书 */
  #sessionStates = $state<Record<string, AssistantSessionRpState>>({});
  #draft = $state<AssistantSessionRpState | null>(null);
  #draftId: string | null = null;
  #draftPresetLocked = $state(false);
  #presetLocks = $state<Record<string, boolean>>({});
  #sessionWrites = $state.raw(new Map<string, Promise<AssistantSessionRpState | null>>());
  #overviewTask: Promise<void> | null = null;
  #previewRequest = 0;
  currentSessionId = $state<string | null>(null);

  preview = $state<RpPromptPreview | null>(null);
  previewLoading = $state(false);
  previewError = $state<string | null>(null);

  #scope = swrCache.scope;

  constructor() {
    swrCache.onScopeChange((scope) => {
      if (scope === this.#scope) return;
      this.#scope = scope;
      this.loaded = false;
      this.loading = false;
      this.#overviewTask = null;
      this.characters = [];
      this.personas = [];
      this.presets = [];
      this.lorePacks = [];
      this.loreEntries = [];
      this.cleaners = [];
      this.defaultPresetId = '';
      this.#sessionStates = {};
      this.#sessionWrites = new Map();
      this.#presetLocks = {};
      this.resetDraft();
      this.currentSessionId = null;
      this.preview = null;
    });
  }

  #emptySession(sessionId?: string): AssistantSessionRpState {
    return {
      session_id: sessionId,
      character_id: null,
      persona_id: null,
      preset_id: null,
      mounted_lore_pack_ids: [],
    };
  }

  get sessionState(): AssistantSessionRpState {
    const sid = this.currentSessionId;
    if (sid) return this.#sessionStates[sid] ?? this.#emptySession(sid);
    return this.#draft ?? this.#emptySession();
  }

  get sessionBusy(): boolean {
    const sid = this.currentSessionId;
    return sid !== null && (!this.#sessionStates[sid] || this.#sessionWrites.has(sid));
  }

  get globalCharacterId(): string {
    const id = data.assistant.value?.default_character_id || 'builtin-assistant';
    return this.characters.length && !this.characters.some((card) => card.id === id) ? 'builtin-assistant' : id;
  }

  get activeCharacter(): RpCharacterCard | null {
    const id = this.sessionState.character_id || this.globalCharacterId;
    return this.characters.find((c) => c.id === id) ??
      this.characters.find((c) => c.id === 'builtin-assistant') ?? null;
  }

  get presetLocked(): boolean {
    const sid = this.currentSessionId;
    if (!sid) return this.#draftPresetLocked;
    const fallback = this.linkedPresetId(this.activeCharacter);
    const explicit = this.sessionState.preset_id;
    return this.#presetLocks[sid] ?? loadScopedPref(this.#scope, `assistant-rp-preset-lock-${sid}`, Boolean(explicit && explicit !== fallback));
  }

  linkedPresetId(card: RpCharacterCard | null): string | null {
    if (card?.default_preset_id && this.presets.some((preset) => preset.id === card.default_preset_id)) {
      return card.default_preset_id;
    }
    const isCustomRp = Boolean(card && card.id !== 'builtin-assistant');
    const fallbackId = isCustomRp ? 'builtin-immersive-rp' : 'builtin-default';
    return (
      this.presets.find((preset) => preset.id === fallbackId)?.id ??
      this.presets.find((preset) => preset.id === 'builtin-default')?.id ??
      (this.defaultPresetId || null)
    );
  }

  get activePersona(): RpUserPersona | null {
    const id = this.sessionState.persona_id;
    return (
      this.personas.find((p) => p.id === id) ??
      this.personas.find((p) => p.is_default) ??
      this.personas[0] ??
      null
    );
  }

  get activePreset(): RpPreset | null {
    const id = this.sessionState.preset_id || this.linkedPresetId(this.activeCharacter);
    return this.presets.find((p) => p.id === id) ?? this.presets[0] ?? null;
  }

  /** 当前会话可用的正则脚本（导入资产自带的脚本只跟随其角色 / 预设） */
  get activeCleaners(): RpTextCleaner[] {
    return scopeRpCleaners(this.cleaners, {
      character: this.activeCharacter,
      preset: this.activePreset,
      mountedPackIds: this.sessionState.mounted_lore_pack_ids,
    });
  }

  get toolsEnabled(): boolean {
    return presetToolsEnabled(this.activePreset);
  }

  get contextEnabled(): boolean {
    return presetContextEnabled(this.activePreset);
  }

  async ensureOverview(force = false): Promise<void> {
    if (this.#overviewTask) return this.#overviewTask;
    if (this.characters.length && !force) return;

    const scope = this.#scope;
    const task = api.rp.overview().then((overview) => {
      if (scope === this.#scope) this.#applyOverview(overview);
    });
    this.#overviewTask = task;
    try {
      await task;
    } finally {
      if (this.#overviewTask === task) this.#overviewTask = null;
    }
  }

  async ensure(force = false): Promise<void> {
    if (this.loading || (this.loaded && !force)) return;
    const scope = this.#scope;
    this.loading = true;
    this.error = null;
    try {
      await this.ensureOverview(force);
      if (scope !== this.#scope) return;
      const lore = await api.rp.listLore();
      if (scope !== this.#scope) return;
      this.loreEntries = lore;
      this.loaded = true;
    } catch (e) {
      if (scope === this.#scope) this.error = errorText(e) || '加载失败';
    } finally {
      if (scope === this.#scope) this.loading = false;
    }
  }

  #applyOverview(overview: RpOverview) {
    this.characters = overview.characters ?? [];
    this.personas = overview.personas ?? [];
    this.presets = overview.presets ?? [];
    this.lorePacks = overview.lore_packs ?? [];
    this.cleaners = overview.cleaners ?? [];
    this.defaultPresetId = overview.default_preset_id ?? '';
    // 若当前尚未绑定具体会话且无草稿，自动恢复上次选中的角色卡（避免重开抽屉或新对话退回默认卡）
    if (!this.currentSessionId && !this.#draft) {
      const savedCharId = loadScopedPref<string | null>(
        this.#scope,
        LAST_CHARACTER_KEY,
        null,
      );
      if (savedCharId && this.characters.some((c) => c.id === savedCharId)) {
        const savedCard = this.characters.find((c) => c.id === savedCharId);
        this.#draft = {
          ...this.#emptySession(),
          character_id: savedCharId,
          preset_id:
            savedCard?.default_preset_id &&
            this.presets.some((p) => p.id === savedCard.default_preset_id)
              ? savedCard.default_preset_id
              : null,
        };
      }
    }
  }

  /** 开启新对话时沿用当前选中的角色卡/人设/预设/世界书草稿，避免每次新开对话都要手动切回角色卡 */
  preserveSelectionForNewSession(): void {
    const prev = this.sessionState;
    const activeChar = this.activeCharacter;
    const activePersona = this.activePersona;
    const activePreset = this.activePreset;
    const presetLocked = this.presetLocked;
    this.currentSessionId = null;
    this.#draftId = null;
    this.#draftPresetLocked = presetLocked;
    this.#draft = {
      ...this.#emptySession(),
      character_id: activeChar?.id ?? prev.character_id ?? null,
      persona_id: activePersona?.id ?? prev.persona_id ?? null,
      preset_id:
        presetLocked || (activePreset?.id && activePreset.id !== this.defaultPresetId)
          ? (activePreset?.id ?? null)
          : null,
      mounted_lore_pack_ids: [...(prev.mounted_lore_pack_ids ?? [])],
    };
    this.invalidatePreview();
  }

  resetDraft(): void {
    this.#draft = null;
    this.#draftId = null;
    this.#draftPresetLocked = false;
    this.invalidatePreview();
  }

  invalidatePreview(): void {
    this.#previewRequest += 1;
    this.preview = null;
    this.previewError = null;
    this.previewLoading = false;
  }

  async prepareSession(sessionId: string | null): Promise<string> {
    if (sessionId) {
      await this.#sessionWrites.get(sessionId)?.catch(() => undefined);
      return sessionId;
    }
    const sid = this.#draftId ??= newId();
    if (this.#draft) {
      const locked = this.#draftPresetLocked;
      const scope = this.#scope;
      const saved = await api.rp.updateSessionRp(sid, this.#draft);
      if (scope === this.#scope && this.#draftId === sid) {
        this.#sessionStates = { ...this.#sessionStates, [sid]: saved };
        this.#presetLocks = { ...this.#presetLocks, [sid]: locked };
        saveScopedPref(scope, `assistant-rp-preset-lock-${sid}`, locked);
      }
    }
    return sid;
  }

  async loadSessionState(sessionId: string | null): Promise<void> {
    if (this.currentSessionId !== sessionId) this.invalidatePreview();
    this.currentSessionId = sessionId;
    if (!sessionId) return;
    const scope = this.#scope;
    if (sessionId === this.#draftId) this.resetDraft();
    if (this.#sessionStates[sessionId]) return;
    try {
      const state = await api.rp.getSessionRp(sessionId);
      if (scope === this.#scope && !this.#sessionStates[sessionId]) {
        this.#sessionStates = { ...this.#sessionStates, [sessionId]: state };
      }
    } catch {
      if (scope === this.#scope && !this.#sessionStates[sessionId]) {
        this.#sessionStates = { ...this.#sessionStates, [sessionId]: this.#emptySession(sessionId) };
      }
    }
  }

  async switchCharacter(characterId: string): Promise<boolean> {
    const card = this.characters.find((character) => character.id === characterId);
    if (!card) return false;
    saveScopedPref(this.#scope, LAST_CHARACTER_KEY, card.id);
    return this.updateSessionState({
      character_id: card.id,
      ...(this.presetLocked ? {} : { preset_id: card.default_preset_id ?? null }),
    });
  }

  async selectSessionPreset(presetId: string | null): Promise<boolean> {
    const sid = this.currentSessionId;
    const scope = this.#scope;
    const ok = await this.updateSessionState({ preset_id: presetId });
    if (ok && scope === this.#scope) {
      if (sid) {
        this.#presetLocks = { ...this.#presetLocks, [sid]: Boolean(presetId) };
        saveScopedPref(scope, `assistant-rp-preset-lock-${sid}`, Boolean(presetId));
      } else {
        this.#draftPresetLocked = Boolean(presetId);
      }
    }
    return ok;
  }

  async updateSessionState(patch: Partial<AssistantSessionRpState>): Promise<boolean> {
    if (this.sessionBusy) return false;
    const scope = this.#scope;
    const sid = this.currentSessionId;
    const prev = this.sessionState;
    const optimistic = { ...prev, ...patch };
    if (!sid) {
      this.#draft = optimistic;
      this.invalidatePreview();
      return true;
    }
    this.#sessionStates = { ...this.#sessionStates, [sid]: optimistic };
    // 角色和预设的改动不能覆盖对话刚更新的宏变量。
    const request = api.rp.getSessionRp(sid).then((fresh) =>
      scope === this.#scope ? api.rp.updateSessionRp(sid, { ...fresh, ...patch }) : null,
    );
    this.#sessionWrites = new Map(this.#sessionWrites).set(sid, request);
    try {
      const saved = await request;
      if (!saved || scope !== this.#scope) return false;
      this.#sessionStates = { ...this.#sessionStates, [sid]: saved };
      if (sid === this.currentSessionId) this.invalidatePreview();
      return true;
    } catch (e) {
      if (scope === this.#scope) {
        this.#sessionStates = { ...this.#sessionStates, [sid]: prev };
        ui.toast(errorText(e), 'danger');
      }
      return false;
    } finally {
      if (this.#sessionWrites.get(sid) === request) {
        const writes = new Map(this.#sessionWrites);
        writes.delete(sid);
        this.#sessionWrites = writes;
      }
    }
  }

  async saveCharacter(card: Partial<RpCharacterCard>): Promise<RpCharacterCard | null> {
    this.busy = true;
    try {
      const exists = Boolean(card.id && this.characters.some((c) => c.id === card.id));
      const saved = exists && card.id
        ? await api.rp.updateCharacter(card.id, card)
        : await api.rp.createCharacter(card);
      // 内置封面与预设由 overview 补齐，保存响应只包含落库字段。
      this.characters = upsert(this.characters, saved);
      if (saved.id.startsWith('builtin-')) {
        await this.ensureOverview(true).catch(() => undefined);
      }
      ui.toast('已保存角色卡', 'success');
      return this.characters.find((item) => item.id === saved.id) ?? saved;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return null;
    } finally {
      this.busy = false;
    }
  }

  async deleteCharacter(id: string): Promise<boolean> {
    this.busy = true;
    try {
      await api.rp.deleteCharacter(id);
      this.characters = this.characters.filter((c) => c.id !== id);
      ui.toast('已删除角色卡', 'success');
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      this.busy = false;
    }
  }

  async savePersona(persona: Partial<RpUserPersona>): Promise<RpUserPersona | null> {
    this.busy = true;
    try {
      const exists = Boolean(persona.id && this.personas.some((p) => p.id === persona.id));
      const saved = exists && persona.id
        ? await api.rp.updatePersona(persona.id, persona)
        : await api.rp.createPersona(persona);
      this.personas = upsert(this.personas, saved);
      ui.toast('已保存人设', 'success');
      return saved;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return null;
    } finally {
      this.busy = false;
    }
  }

  async deletePersona(id: string): Promise<boolean> {
    this.busy = true;
    try {
      await api.rp.deletePersona(id);
      this.personas = this.personas.filter((p) => p.id !== id);
      ui.toast('已删除人设', 'success');
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      this.busy = false;
    }
  }

  async savePreset(preset: Partial<RpPreset>, silent = false): Promise<RpPreset | null> {
    this.busy = true;
    try {
      const exists = Boolean(preset.id && this.presets.some((p) => p.id === preset.id));
      const saved = exists && preset.id
        ? await api.rp.updatePreset(preset.id, preset)
        : await api.rp.createPreset(preset);
      this.presets = upsert(this.presets, saved);
      if (!silent) ui.toast('已保存预设', 'success');
      return saved;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return null;
    } finally {
      this.busy = false;
    }
  }

  async deletePreset(id: string): Promise<boolean> {
    this.busy = true;
    try {
      await api.rp.deletePreset(id);
      this.presets = this.presets.filter((p) => p.id !== id);
      ui.toast('已删除预设', 'success');
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      this.busy = false;
    }
  }

  async createLorePack(name: string): Promise<RpLorePackSummary | null> {
    this.busy = true;
    try {
      const saved = await api.rp.createLorePack({ name });
      this.lorePacks = upsert(this.lorePacks, saved);
      ui.toast('已创建世界书', 'success');
      return saved;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return null;
    } finally {
      this.busy = false;
    }
  }

  async deleteLorePack(packId: string): Promise<boolean> {
    this.busy = true;
    try {
      await api.rp.deleteLorePack(packId);
      this.lorePacks = this.lorePacks.filter((p) => p.id !== packId);
      this.loreEntries = this.loreEntries.filter((e) => e.pack_id !== packId);
      ui.toast('已删除世界书', 'success');
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      this.busy = false;
    }
  }

  async saveLoreEntry(entry: RpLoreEntry): Promise<boolean> {
    this.busy = true;
    try {
      const saved = await api.rp.saveLore(entry);
      this.loreEntries = upsert(this.loreEntries, saved);
      await this.refreshLorePacks();
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      this.busy = false;
    }
  }

  async deleteLoreEntry(id: string): Promise<boolean> {
    this.busy = true;
    try {
      await api.rp.deleteLore(id);
      this.loreEntries = this.loreEntries.filter((e) => e.id !== id);
      await this.refreshLorePacks();
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      this.busy = false;
    }
  }

  async refreshLorePacks(): Promise<void> {
    try {
      this.lorePacks = await api.rp.listLorePacks();
    } catch {
      // 忽略列表刷新失败
    }
  }

  async saveCleaner(cleaner: RpTextCleaner): Promise<boolean> {
    this.busy = true;
    try {
      const saved = await api.rp.saveCleaner(cleaner);
      this.cleaners = upsert(this.cleaners, saved);
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      this.busy = false;
    }
  }

  async deleteCleaner(id: string): Promise<boolean> {
    this.busy = true;
    try {
      await api.rp.deleteCleaner(id);
      this.cleaners = this.cleaners.filter((c) => c.id !== id);
      return true;
    } catch (e) {
      ui.toast(errorText(e), 'danger');
      return false;
    } finally {
      this.busy = false;
    }
  }

  async fetchPreview(sessionId: string | null, draft = '', context?: JsonValue): Promise<void> {
    if (this.previewLoading) return;
    const request = ++this.#previewRequest;
    this.previewLoading = true;
    this.previewError = null;
    try {
      const sid = await this.prepareSession(sessionId);
      const preview = await api.rp.promptPreview(sid, { draft: draft || undefined, context });
      if (request === this.#previewRequest) this.preview = preview;
    } catch (e) {
      if (request === this.#previewRequest) this.previewError = errorText(e);
    } finally {
      if (request === this.#previewRequest) this.previewLoading = false;
    }
  }
}

export const assistantRp = new AssistantRpStore();
