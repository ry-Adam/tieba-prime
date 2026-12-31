export const DEFAULT_WAKE_DEBOUNCE_MS = 2_000;

export interface SleepWakeController {
  trigger: () => void;
  dispose: () => void;
}

/**
 * 休眠唤醒防抖控制器：
 * 在 resume / unlock-screen 等系统事件密集到达时合并为一次回调，
 * 默认等待 2 秒让网络重新就绪后再通知界面恢复并静默补签。
 */
export function createSleepWakeController(
  onWake: () => void,
  debounceMs = DEFAULT_WAKE_DEBOUNCE_MS,
): SleepWakeController {
  const delay = Math.max(0, Math.floor(debounceMs));
  let timer: NodeJS.Timeout | null = null;
  let disposed = false;

  const trigger = () => {
    if (disposed) return;
    if (timer) {
      clearTimeout(timer);
    }
    timer = setTimeout(() => {
      timer = null;
      if (disposed) return;
      onWake();
    }, delay);
  };

  const dispose = () => {
    disposed = true;
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
  };

  return { trigger, dispose };
}

export interface PowerMonitorLike {
  on(event: 'resume' | 'unlock-screen', listener: () => void): unknown;
  removeListener?(event: 'resume' | 'unlock-screen', listener: () => void): unknown;
}

export function bindPowerMonitorWake(
  monitor: PowerMonitorLike,
  onWake: () => void,
  debounceMs = DEFAULT_WAKE_DEBOUNCE_MS,
): () => void {
  const controller = createSleepWakeController(onWake, debounceMs);
  const handleResume = () => controller.trigger();
  const handleUnlock = () => controller.trigger();

  monitor.on('resume', handleResume);
  monitor.on('unlock-screen', handleUnlock);

  return () => {
    controller.dispose();
    monitor.removeListener?.('resume', handleResume);
    monitor.removeListener?.('unlock-screen', handleUnlock);
  };
}
