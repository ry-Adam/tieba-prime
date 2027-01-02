<script lang="ts">
  import Select from '$lib/components/ui/Select.svelte';
  import {
    applyBanReasonChoice,
    BAN_REASON_CUSTOM,
    isNativeBanReason,
    NATIVE_BAN_REASONS,
    resolveBanReasonChoice,
  } from './ban-reason';

  interface Props {
    value?: string;
    id?: string;
    label?: string;
    compact?: boolean;
    disabled?: boolean;
    placeholder?: string;
    maxlength?: number;
    testId?: string;
  }

  let {
    value = $bindable(''),
    id,
    label,
    compact = false,
    disabled = false,
    placeholder = '输入自定义封禁理由（选填）',
    maxlength = 60,
    testId = 'ban-reason',
  }: Props = $props();

  const uid = $props.id();
  const selectId = $derived(id ?? `${uid}-select`);

  let customMode = $state(resolveBanReasonChoice(value) === BAN_REASON_CUSTOM);
  // svelte-ignore state_referenced_locally
  let customDraft = $state(customMode ? value : '');
  let lastSeenValue = value;
  let customInputEl = $state<HTMLInputElement | null>(null);

  const selected = $derived<string>(
    customMode ? BAN_REASON_CUSTOM : resolveBanReasonChoice(value),
  );

  // 同步外部对 value 的重置或预填（如切换用户档案、编辑既有循封规则）
  $effect(() => {
    const current = value;
    if (current === lastSeenValue) return;
    lastSeenValue = current;
    const resolved = resolveBanReasonChoice(current);
    if (resolved === BAN_REASON_CUSTOM) {
      customMode = true;
      customDraft = current;
    } else if (isNativeBanReason(current)) {
      customMode = false;
    } else {
      customMode = false;
      customDraft = '';
    }
  });

  const reasonOptions = $derived([
    { value: '', label: '不填理由（默认）' },
    ...NATIVE_BAN_REASONS.map((preset) => ({ value: preset, label: preset })),
    { value: BAN_REASON_CUSTOM, label: '自定义理由…' },
  ]);

  function handleSelectChange(choice: string) {
    const next = applyBanReasonChoice(choice, customDraft);
    customMode = next.isCustom;
    lastSeenValue = next.value;
    value = next.value;
    if (next.isCustom && typeof requestAnimationFrame !== 'undefined') {
      requestAnimationFrame(() => customInputEl?.focus());
    }
  }

  function handleCustomInput(e: Event) {
    const next = (e.currentTarget as HTMLInputElement).value;
    customDraft = next;
    lastSeenValue = next;
    value = next;
  }
</script>

<div class="flex min-w-0 flex-col {compact ? 'gap-1.5' : 'gap-2'}">
  {#if label}
    <label for={selectId} class="text-sm text-ink-2">{label}</label>
  {/if}
  <Select
    id={selectId}
    class="w-full min-w-0"
    ariaLabel={label ? undefined : '封禁理由'}
    title="选择封禁理由"
    testId={`${testId}-select`}
    value={selected}
    options={reasonOptions}
    {disabled}
    onchange={handleSelectChange}
  />
  {#if customMode}
    <input
      bind:this={customInputEl}
      type="text"
      class="field w-full min-w-0"
      aria-label="自定义封禁理由"
      data-testid={`${testId}-custom`}
      value={value}
      {maxlength}
      {placeholder}
      {disabled}
      oninput={handleCustomInput}
    />
  {/if}
</div>
