import { api, errorText } from '$lib/api';
import { connection } from '$lib/stores/connection.svelte';
import { data } from '$lib/stores/data.svelte';
import { ui } from '$lib/stores/ui.svelte';
import type { AssistantConfig } from '$lib/types';

let queue: Promise<unknown> = Promise.resolve();

/** 助手配置是整份提交的，排队执行避免连续改动互相覆盖 */
export function saveAssistant(change: (config: AssistantConfig) => void): Promise<void> {
  const session = connection.generation;
  const task = queue.then(async () => {
    // 排队期间退出或换了服务器，就不能把旧配置写进新会话
    if (session !== connection.generation) return;
    const before = data.assistant.value;
    if (!before) return;
    const next = JSON.parse(JSON.stringify(before)) as AssistantConfig;
    change(next);
    data.assistant.value = next;
    try {
      const saved = await api.saveAssistantConfig(next);
      if (session === connection.generation) data.assistant.value = saved;
    } catch (error) {
      if (session !== connection.generation) return;
      data.assistant.value = before;
      ui.toast(`没有保存：${errorText(error)}`, 'danger');
    }
  });
  queue = task;
  return task;
}
