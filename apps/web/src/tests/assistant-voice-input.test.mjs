// 在 apps/web 下执行：node --test src/tests/assistant-voice-input.test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { build } from 'vite';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const read = (rel) => fs.readFileSync(path.join(root, rel), 'utf8');

const { output } = await build({
  root,
  configFile: false,
  base: './',
  logLevel: 'error',
  resolve: { alias: { $lib: root + '/src/lib' } },
  plugins: [
    svelte(),
    {
      name: 'assistant-voice-input-test',
      resolveId: (id) => (id === 'test-entry' ? id : null),
      load: (id) =>
        id !== 'test-entry'
          ? null
          : `
        export {
          formatRecordingDuration,
          friendlyVoiceError,
          mergeTranscriptText,
          pickBestRecorderMimeType,
          resolveVoiceEngine,
        } from '$lib/utils/voice-input';
      `,
    },
  ],
  build: {
    write: false,
    target: 'esnext',
    rollupOptions: { input: 'test-entry', preserveEntrySignatures: 'strict' },
  },
});

const {
  formatRecordingDuration,
  friendlyVoiceError,
  mergeTranscriptText,
  pickBestRecorderMimeType,
  resolveVoiceEngine,
} = await import('data:text/javascript;base64,' + Buffer.from(output[0].code).toString('base64'));

test('resolveVoiceEngine handles explicit cloud/native overrides and auto fallbacks', () => {
  assert.equal(
    resolveVoiceEngine({
      mode: 'cloud',
      isMobileShell: true,
      hasBrowserSpeech: true,
      hasMediaRecorder: false,
    }),
    'cloud',
  );
  assert.equal(
    resolveVoiceEngine({
      mode: 'native',
      sttProviderId: 'stt-1',
      assistantProviderProtocol: 'gemini',
      enabledProtocols: ['open_ai_compat'],
      isMobileShell: false,
      hasBrowserSpeech: false,
      hasMediaRecorder: true,
    }),
    'native',
  );

  // auto: explicit STT provider prefers cloud
  assert.equal(
    resolveVoiceEngine({
      mode: 'auto',
      sttProviderId: 'stt-custom',
      assistantProviderProtocol: 'anthropic',
      enabledProtocols: ['anthropic'],
      isMobileShell: true,
      hasBrowserSpeech: true,
      hasMediaRecorder: true,
    }),
    'cloud',
  );

  // auto: supports both repo protocol names and aliases
  for (const proto of ['gemini', 'google_gemini', 'open_ai_compat', 'openai_compatible', 'openai_responses']) {
    assert.equal(
      resolveVoiceEngine({
        mode: 'auto',
        assistantProviderProtocol: proto,
        isMobileShell: true,
        hasBrowserSpeech: true,
        hasMediaRecorder: true,
      }),
      'cloud',
      `expected cloud for protocol ${proto}`,
    );
  }

  // auto: assistant on Claude but another enabled provider supports cloud STT
  assert.equal(
    resolveVoiceEngine({
      mode: 'auto',
      assistantProviderProtocol: 'anthropic',
      enabledProtocols: ['anthropic', 'gemini'],
      isMobileShell: true,
      hasBrowserSpeech: true,
      hasMediaRecorder: true,
    }),
    'cloud',
  );

  // auto: Claude-only falls back to native when mobile shell or browser speech is available
  assert.equal(
    resolveVoiceEngine({
      mode: 'auto',
      assistantProviderProtocol: 'anthropic',
      enabledProtocols: ['anthropic'],
      isMobileShell: true,
      hasBrowserSpeech: false,
      hasMediaRecorder: true,
    }),
    'native',
  );
  assert.equal(
    resolveVoiceEngine({
      mode: 'auto',
      assistantProviderProtocol: 'ollama',
      enabledProtocols: ['ollama'],
      isMobileShell: false,
      hasBrowserSpeech: true,
      hasMediaRecorder: true,
    }),
    'native',
  );

  // auto: no cloud protocol and no native capability falls back to cloud
  assert.equal(
    resolveVoiceEngine({
      mode: 'auto',
      assistantProviderProtocol: 'anthropic',
      enabledProtocols: ['anthropic'],
      isMobileShell: false,
      hasBrowserSpeech: false,
      hasMediaRecorder: true,
    }),
    'cloud',
  );
});

test('mergeTranscriptText joins CJK, English, newlines, and punctuation naturally', () => {
  assert.equal(mergeTranscriptText('', '  你好世界  '), '你好世界');
  assert.equal(mergeTranscriptText('   ', '你好'), '你好');
  assert.equal(mergeTranscriptText('  草稿内容  ', '   '), '草稿内容');
  assert.equal(mergeTranscriptText('帮我查一下', '这个帖子'), '帮我查一下这个帖子');
  assert.equal(mergeTranscriptText('帮我查一下 ', '这个帖子'), '帮我查一下 这个帖子');
  assert.equal(mergeTranscriptText('check this', 'thread'), 'check this thread');
  assert.equal(mergeTranscriptText('check this ', 'thread'), 'check this thread');
  assert.equal(mergeTranscriptText('帮我查', 'Tieba'), '帮我查 Tieba');
  assert.equal(mergeTranscriptText('hello', '世界'), 'hello 世界');
  assert.equal(mergeTranscriptText('第一行\n', '第二行'), '第一行\n第二行');
  assert.equal(mergeTranscriptText('你好', '，请问'), '你好，请问');
  assert.equal(mergeTranscriptText('查一下，', '这个吧'), '查一下，这个吧');
});

test('pickBestRecorderMimeType respects priority order and formats durations/errors', () => {
  const prev = globalThis.MediaRecorder;
  try {
    globalThis.MediaRecorder = {
      isTypeSupported: (mime) => mime === 'audio/mp4' || mime === 'audio/ogg',
    };
    assert.equal(pickBestRecorderMimeType(), 'audio/mp4');

    globalThis.MediaRecorder = {
      isTypeSupported: () => false,
    };
    assert.equal(pickBestRecorderMimeType(), '');
  } finally {
    globalThis.MediaRecorder = prev;
  }

  assert.equal(formatRecordingDuration(0), '0:00');
  assert.equal(formatRecordingDuration(5_400), '0:05');
  assert.equal(formatRecordingDuration(60_000), '1:00');

  assert.match(friendlyVoiceError(Object.assign(new Error('denied'), { name: 'NotAllowedError' })), /权限被拒绝/);
  assert.match(friendlyVoiceError(Object.assign(new Error('missing'), { name: 'NotFoundError' })), /麦克风设备/);
  assert.match(friendlyVoiceError('no-speech'), /未识别到清晰语音/);
  assert.equal(friendlyVoiceError('aborted'), '');
});

test('voice input bridges, API client, composer, drawer, and settings stay wired', () => {
  const bridge = read('src/lib/mobile-bridge.ts');
  assert.match(bridge, /export interface MobileAudioRecordingResult/);
  assert.match(bridge, /export interface MobileSpeechResult/);
  assert.match(bridge, /startAudioRecording[\s\S]*?'start_audio_recording'/);
  assert.match(bridge, /stopAudioRecording[\s\S]*?'stop_audio_recording', \{ cancel \}/);
  assert.match(bridge, /recognizeSpeechNative[\s\S]*?'recognize_speech_native', \{ language \}/);

  const api = read('src/lib/api/assistant.ts');
  assert.match(api, /export interface AssistantTranscribeRequest/);
  assert.match(api, /export interface AssistantTranscribeResponse/);
  assert.match(api, /transcribeAudio:\s*\(body: AssistantTranscribeRequest\)[\s\S]*?'\/api\/assistant\/transcribe', body, MODEL_TIMEOUT/);

  const composer = read('src/lib/components/assistant/AssistantComposer.svelte');
  assert.match(composer, /data-testid="assistant-voice-btn"/);
  assert.match(composer, /data-testid="voice-status-bar"/);
  assert.match(composer, /data-testid="voice-cancel-btn"/);
  assert.match(composer, /data-testid="voice-finish-btn"/);
  assert.match(composer, /正在录音/);
  assert.match(composer, /正在听写…/);
  assert.match(composer, /转写中…/);
  assert.match(composer, /voiceRecorder\.dispose\(\)/);
  assert.match(composer, /mergeTranscriptText/);
  assert.match(composer, /voiceAutoSend/);
  assert.match(composer, /onFocusInput\?: \(\) => void;/);

  const drawer = read('src/lib/components/assistant/AssistantDrawer.svelte');
  for (const prop of [
    '{voiceMode}',
    '{voiceAutoSend}',
    '{sttProviderId}',
    '{sttModel}',
    '{activeProviderProtocol}',
    '{enabledProtocols}',
    'onVoiceError=',
  ]) {
    assert.ok(drawer.includes(prop), `AssistantDrawer missing ${prop}`);
  }

  const settings = read('src/lib/components/settings/AssistantSection.svelte');
  assert.match(settings, /data-testid="settings-voice-input"/);
  assert.match(settings, /自动选择/);
  assert.match(settings, /云端转写 API/);
  assert.match(settings, /系统原生语音/);
  assert.match(settings, /自动跟随（推荐）/);
  assert.match(settings, /留空自动（Gemini 用当前模型，OpenAI 兼容默认 whisper-1 \/ SenseVoiceSmall）/);
  assert.match(settings, /填入输入框（可先编辑）/);
  assert.match(settings, /自动发送/);
  assert.match(settings, /\{#if voiceMode !== 'native'\}/);
});
