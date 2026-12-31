<script module lang="ts">
  import type { Component } from 'svelte';

  type Loader = () => Promise<{ default: Component<any> }>;

  // 模块级缓存：已加载过的组件命中缓存时同步直出，避免切页/返回再走 {#await} 闪出一帧白屏或转圈
  const loadedCache = new WeakMap<Loader, Component<any>>();
</script>

<script lang="ts">
  import State from '../ui/State.svelte';
  import { ui } from '$lib/stores/ui.svelte';

  let {
    loader,
    props = {},
    fallback = 'loading',
  }: {
    loader: Loader;
    props?: Record<string, unknown>;
    fallback?: 'loading' | 'none';
  } = $props();

  let showFallback = $state(false);
  let loadedComp = $state<Component<any> | undefined>(undefined);

  const cachedComp = $derived(loadedCache.get(loader) ?? loadedComp);

  $effect(() => {
    if (fallback !== 'loading' || cachedComp) {
      showFallback = false;
      return;
    }
    showFallback = false;
    const timer = setTimeout(() => (showFallback = true), 140);
    return () => clearTimeout(timer);
  });

  let promise = $derived.by(() => {
    const fn = loader;
    const hit = loadedCache.get(fn);
    if (hit) return null;
    return fn()
      .then((mod) => {
        loadedCache.set(fn, mod.default);
        loadedComp = mod.default;
        return mod;
      })
      .catch((err) => {
        ui.toast('页面模块加载失败，请刷新页面后重试', 'danger', {
          label: '刷新页面',
          run: () => window.location.reload(),
        });
        throw err;
      });
  });
</script>

{#if cachedComp}
  {const Comp = $derived(cachedComp)}
  <Comp {...props} />
{:else if promise}
  {#await promise}
    {#if fallback === 'loading' && showFallback}
      <State loading />
    {/if}
  {:then mod}
    {const Comp = $derived(mod.default)}
    <Comp {...props} />
  {:catch}
    {#if fallback === 'loading'}
      <State
        title="页面加载失败"
        text="可能刚刚完成版本更新，刷新页面即可恢复。"
        retry={() => window.location.reload()}
      />
    {/if}
  {/await}
{/if}
