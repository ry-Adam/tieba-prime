<script lang="ts">
  import { BAN_DAYS, MAX_BAN_DAYS } from '$lib/utils/labels';
  interface Props {
    value: number;
    max?: number;
    /** 当前已识别的可封上限，仅用于弱化提示而不锁死 30/90 天按钮 */
    detectedMax?: number;
  }
  let { value = $bindable(), max = MAX_BAN_DAYS, detectedMax = MAX_BAN_DAYS }: Props = $props();
  // svelte-ignore state_referenced_locally
  let custom = $state(!(BAN_DAYS as readonly number[]).includes(value));
</script>

<div role="group" aria-label="封禁天数">
  <div class="grid max-w-md grid-cols-3 gap-1.5 sm:grid-cols-6">
    {#each BAN_DAYS as day (day)}
      <button
        type="button"
        class="chip min-w-0 justify-center px-2 whitespace-nowrap tabular-nums {day > detectedMax ? 'opacity-75' : ''}"
        aria-label="{day} 天"
        aria-pressed={!custom && value === day}
        onclick={() => {
          custom = false;
          value = day;
        }}>{day}天</button
      >
    {/each}
    <button type="button" class="chip min-w-0 justify-center px-2 whitespace-nowrap" aria-pressed={custom} onclick={() => (custom = true)}>自定义</button>
  </div>
  {#if custom}
    <label class="mt-2 flex items-center gap-2 text-sm text-ink-2">
      <input
        class="field w-20 tabular-nums"
        type="number"
        inputmode="numeric"
        min="1"
        {max}
        {value}
        aria-label="自定义天数"
        onchange={(e) => {
          value = Math.min(max, Math.max(1, Math.round(Number(e.currentTarget.value) || 1)));
          e.currentTarget.value = String(value);
        }}
      />天，最多 {max} 天
    </label>
  {/if}
  {#if detectedMax < 30 && value > 10}
    <p class="mt-1.5 text-xs text-warn-text">
      10 天以上需超级会员，提交成功将自动识别同步
    </p>
  {/if}
</div>
