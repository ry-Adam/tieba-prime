import {
  assistantApi,
  type AssistantTranscribeRequest,
  type AssistantTranscribeResponse,
} from '$lib/api/assistant';
import { errorText } from '$lib/api/http';
import { mobile } from '$lib/mobile-bridge';
import type { AssistantConfig } from '$lib/types';

export type VoiceInputMode = 'auto' | 'cloud' | 'native';
export type VoiceEngine = 'cloud' | 'native';
export type VoicePhase = 'idle' | 'recording' | 'transcribing';

/** 与并行后端新增的可选语音配置字段保持前后兼容 */
export type AssistantConfigWithVoice = AssistantConfig & {
  voice_input_mode?: VoiceInputMode | null;
  voice_auto_send?: boolean | null;
  stt_provider_id?: string | null;
  stt_model?: string | null;
};

export interface ResolveVoiceEngineOptions {
  mode?: VoiceInputMode | string | null;
  sttProviderId?: string | null;
  assistantProviderProtocol?: string | null;
  enabledProtocols?: string[];
  isMobileShell: boolean;
  hasBrowserSpeech: boolean;
  hasMediaRecorder: boolean;
}

export interface VoiceSessionResult {
  text: string;
  cancelled: boolean;
  engine: VoiceEngine;
  providerId?: string;
  model?: string;
}

export interface VoiceStartOptions {
  engine: VoiceEngine;
  language?: string;
  providerId?: string | null;
  model?: string | null;
  onInterim?: (text: string) => void;
  onResult?: (result: VoiceSessionResult) => void;
  onError?: (message: string) => void;
  onPhaseChange?: (phase: VoicePhase) => void;
}

export interface VoiceRecorder {
  readonly phase: VoicePhase;
  readonly engine: VoiceEngine | null;
  start(options: VoiceStartOptions): Promise<void>;
  stop(): Promise<void>;
  cancel(): void;
  dispose(): void;
}

export interface VoiceRecorderDeps {
  transcribe?: (body: AssistantTranscribeRequest) => Promise<AssistantTranscribeResponse>;
  isMobile?: () => boolean;
}

export const MAX_RECORDING_DURATION_MS = 60_000;
export const DEFAULT_VOICE_LANGUAGE = 'zh-CN';

export const RECORDER_MIME_CANDIDATES = [
  'audio/webm;codecs=opus',
  'audio/webm',
  'audio/mp4',
  'audio/ogg;codecs=opus',
  'audio/ogg',
] as const;

const CLOUD_STT_PROTOCOLS = new Set([
  'gemini',
  'google_gemini',
  'open_ai_compat',
  'openai_compatible',
  'openai_responses',
]);

const TRAILING_NO_SPACE_RE = /[\s\u3000\u3001\u3002\uff01\uff08\uff0c\uff1a\uff1b\uff1f\u201c\u2018\u300a\u3010]$/;
const LEADING_NO_SPACE_RE = /^[\s\u3000\u3001\u3002\uff01\uff09\uff0c\uff1a\uff1b\uff1f\u201d\u2019\u300b\u3011,.!?;:)\]]/;
const CJK_END_RE = /[\u3400-\u9fff\uf900-\ufaff]$/;
const CJK_START_RE = /^[\u3400-\u9fff\uf900-\ufaff]/;

interface BrowserSpeechRecognitionAlternative {
  transcript?: string;
}

interface BrowserSpeechRecognitionResult {
  readonly isFinal?: boolean;
  readonly length: number;
  [index: number]: BrowserSpeechRecognitionAlternative;
}

interface BrowserSpeechRecognitionEvent {
  readonly resultIndex?: number;
  readonly results: ArrayLike<BrowserSpeechRecognitionResult>;
}

interface BrowserSpeechRecognitionErrorEvent {
  readonly error?: string;
  readonly message?: string;
}

interface BrowserSpeechRecognition {
  lang: string;
  interimResults: boolean;
  continuous: boolean;
  onresult: ((event: BrowserSpeechRecognitionEvent) => void) | null;
  onerror: ((event: BrowserSpeechRecognitionErrorEvent) => void) | null;
  onend: (() => void) | null;
  start(): void;
  stop(): void;
  abort(): void;
}

type BrowserSpeechRecognitionCtor = new () => BrowserSpeechRecognition;

type SpeechWindow = Window & {
  SpeechRecognition?: BrowserSpeechRecognitionCtor;
  webkitSpeechRecognition?: BrowserSpeechRecognitionCtor;
};

export function isCloudSttProtocol(protocol?: string | null): boolean {
  if (!protocol) return false;
  return CLOUD_STT_PROTOCOLS.has(protocol.trim().toLowerCase());
}

/** 按配置模式与当前环境解析应使用的语音引擎 */
export function resolveVoiceEngine(options: ResolveVoiceEngineOptions): VoiceEngine {
  if (options.mode === 'cloud') return 'cloud';
  if (options.mode === 'native') return 'native';

  if (options.sttProviderId?.trim()) return 'cloud';
  if (isCloudSttProtocol(options.assistantProviderProtocol)) return 'cloud';
  if (options.enabledProtocols?.some((proto) => isCloudSttProtocol(proto))) return 'cloud';
  if (options.isMobileShell || options.hasBrowserSpeech) return 'native';
  if (options.hasMediaRecorder) return 'cloud';
  return 'cloud';
}

/** 将转写结果自然拼接到现有草稿中并去除首尾多余空白 */
export function mergeTranscriptText(existing: string, spoken: string): string {
  const cleanSpoken = spoken.trim();
  if (!cleanSpoken) return existing.trim();

  const base = existing.trimStart();
  if (!base.trim()) return cleanSpoken;

  const trimmedEnd = base.trimEnd();
  const trailingWs = base.slice(trimmedEnd.length);
  if (trailingWs.includes('\n')) {
    return `${trimmedEnd}${trailingWs}${cleanSpoken}`.trim();
  }
  if (trailingWs.length > 0) {
    return `${trimmedEnd} ${cleanSpoken}`.trim();
  }
  if (
    TRAILING_NO_SPACE_RE.test(trimmedEnd) ||
    LEADING_NO_SPACE_RE.test(cleanSpoken) ||
    (CJK_END_RE.test(trimmedEnd) && CJK_START_RE.test(cleanSpoken))
  ) {
    return `${trimmedEnd}${cleanSpoken}`.trim();
  }
  return `${trimmedEnd} ${cleanSpoken}`.trim();
}

/** 按优先级挑选浏览器支持的最佳录音 MIME 类型 */
export function pickBestRecorderMimeType(): string {
  if (typeof MediaRecorder === 'undefined' || typeof MediaRecorder.isTypeSupported !== 'function') {
    return '';
  }
  for (const mime of RECORDER_MIME_CANDIDATES) {
    try {
      if (MediaRecorder.isTypeSupported(mime)) return mime;
    } catch {
      // 忽略个别 WebView 对特定 mime 的检测异常
    }
  }
  return '';
}

function getSpeechRecognitionCtor(): BrowserSpeechRecognitionCtor | null {
  if (typeof window === 'undefined') return null;
  const win = window as SpeechWindow;
  return win.SpeechRecognition ?? win.webkitSpeechRecognition ?? null;
}

export function hasBrowserSpeechRecognition(): boolean {
  return getSpeechRecognitionCtor() !== null;
}

export function hasMediaRecorderSupport(): boolean {
  return (
    typeof MediaRecorder !== 'undefined' &&
    typeof navigator !== 'undefined' &&
    typeof navigator.mediaDevices?.getUserMedia === 'function'
  );
}

export function formatRecordingDuration(ms: number): string {
  const totalSeconds = Math.max(0, Math.floor(ms / 1000));
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return `${minutes}:${String(seconds).padStart(2, '0')}`;
}

function mimeTypeToFilename(mimeType: string): string {
  const lower = mimeType.toLowerCase();
  if (lower.includes('mp4') || lower.includes('m4a') || lower.includes('aac')) return 'voice.m4a';
  if (lower.includes('ogg')) return 'voice.ogg';
  if (lower.includes('wav')) return 'voice.wav';
  if (lower.includes('mpeg') || lower.includes('mp3')) return 'voice.mp3';
  return 'voice.webm';
}

function blobToBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === 'string' ? reader.result : '';
      const comma = result.indexOf(',');
      resolve(comma >= 0 ? result.slice(comma + 1) : result);
    };
    reader.onerror = () => reject(new Error('读取录音数据失败，请重试'));
    reader.readAsDataURL(blob);
  });
}

/** 将麦克风、权限、识别与网络异常转换为易懂的中文提示 */
export function friendlyVoiceError(error: unknown, fallback = '语音输入失败，请重试'): string {
  if (typeof error === 'string') {
    const code = error.trim();
    if (!code) return fallback;
    const lower = code.toLowerCase();
    if (lower === 'aborted' || lower === 'cancelled' || lower === 'canceled') return '';
    if (lower === 'no-speech') return '未识别到清晰语音，请靠近麦克风重试';
    if (lower === 'audio-capture') return '未检测到可用的麦克风设备';
    if (lower === 'not-allowed' || lower === 'service-not-allowed') {
      return '麦克风权限被拒绝，请在系统或浏览器设置中允许访问麦克风';
    }
    if (lower === 'network') return '语音识别网络异常，请检查网络或切换为云端转写 API';
    if (lower === 'language-not-supported') {
      return '当前设备不支持中文语音识别，可在设置中切换为云端转写 API';
    }
    if (lower.includes('permission') || lower.includes('denied') || code.includes('权限')) {
      return '麦克风权限被拒绝，请在系统或浏览器设置中允许访问麦克风';
    }
    return code;
  }

  if (error instanceof Error) {
    const name = error.name;
    const message = error.message || '';
    const lower = message.toLowerCase();
    if (
      name === 'NotAllowedError' ||
      name === 'PermissionDeniedError' ||
      lower.includes('permission denied') ||
      lower.includes('not allowed') ||
      message.includes('权限')
    ) {
      return '麦克风权限被拒绝，请在系统或浏览器设置中允许访问麦克风';
    }
    if (
      name === 'NotFoundError' ||
      name === 'DevicesNotFoundError' ||
      lower.includes('requested device not found') ||
      lower.includes('no microphone')
    ) {
      return '未检测到可用的麦克风设备';
    }
    if (name === 'NotReadableError' || name === 'TrackStartError') {
      return '麦克风正被其他应用占用或无法启动，请稍后重试';
    }
    const text = errorText(error);
    return text || fallback;
  }

  return fallback;
}

function stopStreamTracks(stream: MediaStream | null): void {
  if (!stream) return;
  for (const track of stream.getTracks()) {
    try {
      track.stop();
    } catch {
      // 忽略已停止轨道的异常
    }
  }
}

interface ActiveVoiceSession {
  id: number;
  engine: VoiceEngine;
  language: string;
  providerId: string | null;
  model: string | null;
  cancelled: boolean;
  finishing: boolean;
  timer: ReturnType<typeof setTimeout> | null;
  options: VoiceStartOptions;
  stopFn: (cancel: boolean) => Promise<void>;
}

/** 创建可复用、可随时取消且不会泄漏麦克风资源的语音输入会话控制器 */
export function createVoiceRecorder(deps: VoiceRecorderDeps = {}): VoiceRecorder {
  const transcribe = deps.transcribe ?? ((body) => assistantApi.transcribeAudio(body));
  const checkMobile = deps.isMobile ?? (() => mobile.available);

  let phase: VoicePhase = 'idle';
  let active: ActiveVoiceSession | null = null;
  let seq = 0;

  const isCurrent = (session: ActiveVoiceSession) => active === session && session.id === seq && !session.cancelled;

  const setPhase = (next: VoicePhase, options?: VoiceStartOptions) => {
    phase = next;
    options?.onPhaseChange?.(next);
  };

  const clearTimer = (session: ActiveVoiceSession) => {
    if (session.timer) {
      clearTimeout(session.timer);
      session.timer = null;
    }
  };

  const finishSession = (session: ActiveVoiceSession, nextPhase: VoicePhase = 'idle') => {
    clearTimer(session);
    if (active === session) {
      active = null;
      setPhase(nextPhase, session.options);
    }
  };

  const emitError = (session: ActiveVoiceSession, raw: unknown, fallback?: string) => {
    if (!isCurrent(session)) return;
    const msg = friendlyVoiceError(raw, fallback);
    finishSession(session, 'idle');
    if (msg) session.options.onError?.(msg);
  };

  const runTranscribe = async (
    session: ActiveVoiceSession,
    audioBase64: string,
    mimeType: string,
    filename: string,
  ) => {
    if (!isCurrent(session)) return;
    if (!audioBase64.trim()) {
      emitError(session, '未录制到有效音频，请重试');
      return;
    }
    setPhase('transcribing', session.options);
    try {
      const result = await transcribe({
        audio_base64: audioBase64,
        mime_type: mimeType || 'audio/webm',
        filename: filename || mimeTypeToFilename(mimeType || 'audio/webm'),
        language: session.language,
        provider_id: session.providerId,
        model: session.model,
      });
      if (!isCurrent(session)) return;
      const text = (result?.text ?? '').trim();
      if (!text) {
        emitError(session, '未识别到有效内容，请重试');
        return;
      }
      finishSession(session, 'idle');
      session.options.onResult?.({
        text,
        cancelled: false,
        engine: 'cloud',
        providerId: result.provider_id,
        model: result.model,
      });
    } catch (error) {
      emitError(session, error, '转写失败，请检查网络和模型配置');
    }
  };

  const startMobileCloud = async (session: ActiveVoiceSession) => {
    const startRes = await mobile.startAudioRecording();
    if (!isCurrent(session)) {
      void mobile.stopAudioRecording(true).catch(() => {});
      return;
    }
    if (!startRes?.ok) {
      throw new Error('无法启动录音，请检查麦克风权限');
    }

    session.stopFn = async (cancel: boolean) => {
      clearTimer(session);
      if (cancel) {
        finishSession(session, 'idle');
        await mobile.stopAudioRecording(true).catch(() => {});
        return;
      }
      if (session.finishing) return;
      session.finishing = true;
      setPhase('transcribing', session.options);
      try {
        const recorded = await mobile.stopAudioRecording(false);
        if (!isCurrent(session)) return;
        if (!recorded?.ok || !recorded.audioBase64?.trim()) {
          emitError(session, '未录制到有效音频，请重试');
          return;
        }
        await runTranscribe(
          session,
          recorded.audioBase64,
          recorded.mimeType || 'audio/mp4',
          recorded.filename || mimeTypeToFilename(recorded.mimeType || 'audio/mp4'),
        );
      } catch (error) {
        emitError(session, error, '停止录音失败，请重试');
      }
    };

    session.timer = setTimeout(() => {
      if (isCurrent(session)) void session.stopFn(false);
    }, MAX_RECORDING_DURATION_MS);
  };

  const startBrowserCloud = async (session: ActiveVoiceSession) => {
    if (!hasMediaRecorderSupport()) {
      throw new Error('当前浏览器不支持录音，请在设置中切换为系统原生语音');
    }

    const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
    if (!isCurrent(session)) {
      stopStreamTracks(stream);
      return;
    }

    const preferredMime = pickBestRecorderMimeType();
    let recorder: MediaRecorder;
    try {
      recorder = preferredMime ? new MediaRecorder(stream, { mimeType: preferredMime }) : new MediaRecorder(stream);
    } catch (error) {
      stopStreamTracks(stream);
      throw error;
    }

    const chunks: Blob[] = [];
    let released = false;
    let stopResolved = false;
    let resolveStopped: (() => void) | null = null;
    const stoppedPromise = new Promise<void>((resolve) => {
      resolveStopped = () => {
        if (stopResolved) return;
        stopResolved = true;
        resolve();
      };
    });

    const releaseStream = () => {
      if (released) return;
      released = true;
      stopStreamTracks(stream);
    };

    recorder.addEventListener('dataavailable', (event: BlobEvent) => {
      if (event.data && event.data.size > 0) chunks.push(event.data);
    });
    recorder.addEventListener('stop', () => {
      releaseStream();
      resolveStopped?.();
    });
    recorder.addEventListener('error', () => {
      releaseStream();
      resolveStopped?.();
    });

    session.stopFn = async (cancel: boolean) => {
      clearTimer(session);
      if (cancel) {
        if (recorder.state !== 'inactive') {
          try {
            recorder.stop();
          } catch {
            // 忽略停止异常，下面会兜底释放音轨
          }
        }
        releaseStream();
        finishSession(session, 'idle');
        return;
      }

      if (session.finishing) return;
      session.finishing = true;
      setPhase('transcribing', session.options);

      try {
        if (recorder.state !== 'inactive') {
          recorder.stop();
          await stoppedPromise;
        } else {
          releaseStream();
        }
        if (!isCurrent(session)) return;
        const actualMime = recorder.mimeType || preferredMime || chunks[0]?.type || 'audio/webm';
        const blob = new Blob(chunks, { type: actualMime });
        if (blob.size <= 0) {
          emitError(session, '未录制到有效音频，请重试');
          return;
        }
        const base64 = await blobToBase64(blob);
        if (!isCurrent(session)) return;
        await runTranscribe(session, base64, actualMime, mimeTypeToFilename(actualMime));
      } catch (error) {
        releaseStream();
        emitError(session, error, '录音处理失败，请重试');
      }
    };

    try {
      recorder.start();
    } catch (error) {
      releaseStream();
      throw error;
    }

    session.timer = setTimeout(() => {
      if (isCurrent(session)) void session.stopFn(false);
    }, MAX_RECORDING_DURATION_MS);
  };

  const startMobileNative = (session: ActiveVoiceSession) => {
    session.stopFn = async (cancel: boolean) => {
      clearTimer(session);
      if (cancel) {
        finishSession(session, 'idle');
      }
    };

    void mobile
      .recognizeSpeechNative(session.language)
      .then((res) => {
        if (!isCurrent(session)) return;
        if (res?.cancelled) {
          finishSession(session, 'idle');
          return;
        }
        if (!res?.ok) {
          emitError(session, res?.error || '系统语音识别失败，请重试');
          return;
        }
        const text = (res.text ?? '').trim();
        if (!text) {
          emitError(session, '未识别到有效内容，请重试');
          return;
        }
        finishSession(session, 'idle');
        session.options.onResult?.({
          text,
          cancelled: false,
          engine: 'native',
        });
      })
      .catch((error) => {
        emitError(session, error, '系统语音识别失败，请重试');
      });
  };

  const startBrowserNative = (session: ActiveVoiceSession) => {
    const Ctor = getSpeechRecognitionCtor();
    if (!Ctor) {
      throw new Error('当前浏览器不支持系统原生语音识别，请在设置中切换为云端转写 API');
    }

    const recognition = new Ctor();
    recognition.lang = session.language;
    recognition.interimResults = true;
    recognition.continuous = false;

    let finalText = '';
    let interimText = '';
    let lastError: string | null = null;
    let settled = false;

    const detachHandlers = () => {
      recognition.onresult = null;
      recognition.onerror = null;
      recognition.onend = null;
    };

    recognition.onresult = (event) => {
      if (!isCurrent(session)) return;
      let nextFinal = '';
      let nextInterim = '';
      for (let i = 0; i < event.results.length; i += 1) {
        const result = event.results[i];
        const transcript = result?.[0]?.transcript ?? '';
        if (!transcript) continue;
        if (result.isFinal) nextFinal += transcript;
        else nextInterim += transcript;
      }
      finalText = nextFinal;
      interimText = nextInterim;
      const preview = `${finalText}${interimText}`.trim();
      if (preview) session.options.onInterim?.(preview);
    };

    recognition.onerror = (event) => {
      if (!isCurrent(session)) return;
      const mapped = friendlyVoiceError(event?.error || event?.message || '');
      if (mapped) lastError = mapped;
    };

    recognition.onend = () => {
      if (settled) return;
      settled = true;
      clearTimer(session);
      detachHandlers();
      if (!isCurrent(session)) {
        if (active === session) finishSession(session, 'idle');
        return;
      }
      const text = `${finalText}${interimText}`.trim();
      if (text) {
        finishSession(session, 'idle');
        session.options.onResult?.({
          text,
          cancelled: false,
          engine: 'native',
        });
      } else {
        emitError(session, lastError || '未识别到清晰语音，请靠近麦克风重试');
      }
    };

    session.stopFn = async (cancel: boolean) => {
      clearTimer(session);
      if (cancel) {
        settled = true;
        detachHandlers();
        try {
          recognition.abort();
        } catch {
          // 忽略中止异常
        }
        finishSession(session, 'idle');
        return;
      }
      if (session.finishing) return;
      session.finishing = true;
      try {
        recognition.stop();
      } catch {
        // 如果已结束则由 onend/兜底收尾
      }
    };

    try {
      recognition.start();
    } catch (error) {
      detachHandlers();
      throw error;
    }

    session.timer = setTimeout(() => {
      if (isCurrent(session)) void session.stopFn(false);
    }, MAX_RECORDING_DURATION_MS);
  };

  const cancel = () => {
    const current = active;
    seq += 1;
    if (!current) {
      phase = 'idle';
      return;
    }
    current.cancelled = true;
    clearTimer(current);
    active = null;
    phase = 'idle';
    current.options.onPhaseChange?.('idle');
    void current.stopFn(true).catch(() => {});
  };

  const stop = async () => {
    const current = active;
    if (!current || current.cancelled) return;
    await current.stopFn(false);
  };

  const start = async (options: VoiceStartOptions) => {
    cancel();
    seq += 1;
    const session: ActiveVoiceSession = {
      id: seq,
      engine: options.engine,
      language: options.language?.trim() || DEFAULT_VOICE_LANGUAGE,
      providerId: options.providerId?.trim() || null,
      model: options.model?.trim() || null,
      cancelled: false,
      finishing: false,
      timer: null,
      options,
      stopFn: async () => {},
    };
    active = session;
    setPhase('recording', options);

    try {
      if (options.engine === 'cloud') {
        if (checkMobile()) await startMobileCloud(session);
        else await startBrowserCloud(session);
      } else if (checkMobile()) {
        startMobileNative(session);
      } else {
        startBrowserNative(session);
      }
    } catch (error) {
      if (isCurrent(session)) {
        const msg = friendlyVoiceError(error, '无法启动语音输入，请重试');
        finishSession(session, 'idle');
        if (msg) options.onError?.(msg);
      }
    }
  };

  return {
    get phase() {
      return phase;
    },
    get engine() {
      return active?.engine ?? null;
    },
    start,
    stop,
    cancel,
    dispose: cancel,
  };
}
