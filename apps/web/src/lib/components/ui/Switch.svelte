<script lang="ts">
  interface Props {
    checked: boolean;
    label: string;
    onchange?: (value: boolean) => void;
    disabled?: boolean;
  }
  let { checked = $bindable(), label, onchange, disabled = false }: Props = $props();
</script>

<button
  type="button"
  role="switch"
  aria-checked={checked}
  aria-label={label}
  title={label}
  {disabled}
  class="group/switch flex shrink-0 items-center justify-center rounded-full disabled:cursor-not-allowed pointer-coarse:h-9 pointer-coarse:w-11"
  onclick={() => {
    // 传了 onchange 就由外部决定新值，请求失败时开关不会骗人
    if (onchange) onchange(!checked);
    else checked = !checked;
  }}
>
  <span
    class="relative h-5 w-9 rounded-full transition-colors group-disabled/switch:opacity-60 {checked ? 'bg-accent' : 'bg-line-strong'}"
  >
    <span class="absolute top-0.5 left-0.5 size-4 rounded-full bg-white shadow-sm transition-transform {checked ? 'translate-x-4' : ''}"></span>
  </span>
</button>
