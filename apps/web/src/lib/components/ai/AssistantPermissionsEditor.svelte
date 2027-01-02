<script lang="ts">
  import RotateCcw from 'lucide-svelte/icons/rotate-ccw';
  import ShieldAlert from 'lucide-svelte/icons/shield-alert';
  import type { RpPresetPermissions } from '$lib/api/assistant-rp';
  import type { AssistantPermissions, PermissionPolicy } from '$lib/types';
  import { permissionDomain } from '$lib/utils/labels';
  import InfoTip from '../ui/InfoTip.svelte';
  import Segmented from '../ui/Segmented.svelte';
  import Switch from '../ui/Switch.svelte';
  import {
    clampPermissionPolicy,
    countPresetPermissionOverrides,
    effectiveGlobalPolicy,
    isPresetOptionAllowedByGlobal,
    RP_PERMISSION_DOMAINS,
    type RpPermissionDomain,
  } from './rp-display';

  type PresetSelection = 'inherit' | PermissionPolicy;

  type GlobalProps = {
    mode: 'global';
    permissions: AssistantPermissions;
    disabled?: boolean;
    onToggleReadOnly?: (on: boolean) => void;
    onChangePolicy?: (domain: RpPermissionDomain, policy: PermissionPolicy) => void;
  };

  type PresetProps = {
    mode: 'preset';
    globalPermissions: AssistantPermissions;
    value: RpPresetPermissions;
    disabled?: boolean;
    onchangePreset?: (next: RpPresetPermissions) => void;
  };

  let props: GlobalProps | PresetProps = $props();

  const POLICY_OPTIONS: ReadonlyArray<{ value: PermissionPolicy; label: string }> = [
    { value: 'direct', label: '直接' },
    { value: 'confirm', label: '需确认' },
    { value: 'disabled', label: '禁用' },
  ];

  const POLICY_LABEL: Record<PermissionPolicy, string> = {
    direct: '直接',
    confirm: '需确认',
    disabled: '禁用',
  };

  const WARN_TIPS: Partial<Record<RpPermissionDomain, string>> = {
    moderation_write: '涉及封禁、批量封禁、删帖、解封及处理申诉，建议保持「需确认」',
    loop_ban_write: '可新建、暂停或修改定时续封任务，建议保持「需确认」',
  };

  const presetOverrideCount = $derived(
    props.mode === 'preset' ? countPresetPermissionOverrides(props.value) : 0,
  );

  function buildPresetOptions(globalPolicy: PermissionPolicy) {
    return [
      { value: 'inherit' as PresetSelection, label: '跟随全局' },
      ...POLICY_OPTIONS.map((opt) => {
        const allowed = isPresetOptionAllowedByGlobal(globalPolicy, opt.value);
        return {
          value: opt.value as PresetSelection,
          label: opt.label,
          disabled: !allowed,
          title: allowed ? undefined : '受全局权限上限限制',
        };
      }),
    ];
  }

  function handlePresetChange(domain: RpPermissionDomain, selection: PresetSelection) {
    if (props.mode !== 'preset') return;
    const next: RpPresetPermissions = { ...props.value };
    if (selection === 'inherit') {
      next[domain] = null;
    } else {
      next[domain] = selection;
    }
    props.onchangePreset?.(next);
  }

  function resetAllToInherit() {
    if (props.mode !== 'preset') return;
    props.onchangePreset?.({});
  }
</script>

{#if props.mode === 'global'}
  <div class="card divide-y divide-line" data-testid="assistant-permissions-editor">
    <div class="flex items-center gap-4 px-4 py-3">
      <span class="min-w-0 flex-1 font-medium">只读模式</span>
      <Switch
        checked={props.permissions.read_only_lock}
        disabled={props.disabled}
        label="只读模式"
        onchange={(on) => props.onToggleReadOnly?.(on)}
      />
    </div>
    {#each RP_PERMISSION_DOMAINS as domain (domain)}
      {const info = $derived(permissionDomain[domain])}
      {const locked = $derived(props.permissions.read_only_lock && info.write)}
      {const warnTip = $derived(WARN_TIPS[domain] ?? null)}
      <div class="flex flex-wrap items-center gap-x-4 gap-y-2 px-4 py-2.5">
        <span class="flex min-w-48 flex-1 items-center gap-1.5">
          <span>{info.label}</span>
          {#if warnTip}<InfoTip variant="warn" text={warnTip} label="{info.label}风险提醒" />{/if}
        </span>
        <Segmented
          size="sm"
          label="{info.label}权限"
          disabled={locked || props.disabled}
          options={POLICY_OPTIONS}
          value={locked ? 'disabled' : props.permissions[domain]}
          onchange={(policy) => props.onChangePolicy?.(domain, policy)}
        />
      </div>
    {/each}
  </div>
{:else}
  <div class="space-y-2" data-testid="preset-permissions-editor">
    {#if props.globalPermissions.read_only_lock}
      <div
        class="flex items-center gap-2 rounded-lg border border-warn/35 bg-warn-soft/60 px-2.5 py-1.5 text-[11px] text-warn-text"
        role="status"
      >
        <ShieldAlert size={13} class="shrink-0" />
        <span>全局只读模式已开启，写操作域已锁定</span>
      </div>
    {/if}

    <div class="divide-y divide-line overflow-hidden rounded-lg border border-line bg-panel">
      {#each RP_PERMISSION_DOMAINS as domain (domain)}
        {const info = $derived(permissionDomain[domain])}
        {const globalPolicy = $derived(effectiveGlobalPolicy(props.globalPermissions, domain))}
        {const rawOverride = $derived(props.value[domain] ?? null)}
        {const selection = $derived<PresetSelection>(rawOverride ?? 'inherit')}
        {const clamped = $derived(clampPermissionPolicy(globalPolicy, rawOverride))}
        {const isClamped = $derived(rawOverride !== null && clamped !== rawOverride)}
        {const lockedByReadOnly = $derived(props.globalPermissions.read_only_lock && info.write)}
        <div class="flex flex-wrap items-center justify-between gap-x-3 gap-y-1.5 px-2.5 py-2">
          <div class="flex min-w-28 items-center gap-1.5">
            <span class="text-xs text-ink">{info.label}</span>
            {#if lockedByReadOnly}
              <span class="rounded-sm bg-sunken px-1 py-0.5 text-[10px] text-ink-3 whitespace-nowrap">只读锁定</span>
            {:else if isClamped}
              <span class="rounded-sm bg-warn-soft px-1 py-0.5 text-[10px] text-warn-text whitespace-nowrap">生效：{POLICY_LABEL[clamped]}</span>
            {/if}
          </div>
          <Segmented
            size="sm"
            label="{info.label}预设权限"
            disabled={props.disabled}
            options={buildPresetOptions(globalPolicy)}
            value={selection}
            onchange={(next) => handlePresetChange(domain, next)}
          />
        </div>
      {/each}
    </div>

    {#if presetOverrideCount > 0}
      <div class="flex justify-end">
        <button
          type="button"
          class="btn btn-quiet h-7 gap-1 px-2 text-[11px] text-ink-2 hover:text-ink"
          disabled={props.disabled}
          onclick={resetAllToInherit}
        >
          <RotateCcw size={11} />全部跟随全局
        </button>
      </div>
    {/if}
  </div>
{/if}
