<script lang="ts">
  import { emoticonUrl, lookupTiebaEmoticon, type TiebaEmoticonSpec } from '$lib/utils/emoticons';

  let {
    name,
    spec: specProp,
    sizeClass = 'h-[1.24em] w-[1.24em]',
  }: {
    name: string;
    spec?: TiebaEmoticonSpec;
    sizeClass?: string;
  } = $props();

  const spec = $derived(specProp ?? lookupTiebaEmoticon(name));
  let src = $derived(spec ? emoticonUrl(spec.id) : '');
</script>

{#if src && spec}
  <img
    {src}
    alt={`#(${name})`}
    title={name}
    data-tieba-emoticon={name}
    class="inline-block shrink-0 align-[-0.22em] object-contain select-none {sizeClass}"
    loading="lazy"
    decoding="async"
    onerror={() => {
      const fallback = spec && emoticonUrl(spec.id, true);
      src = fallback && fallback !== src ? fallback : '';
    }}
  />
{:else}
  {`#(${name})`}
{/if}
