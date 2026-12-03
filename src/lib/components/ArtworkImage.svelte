<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    sources,
    youtubeId,
    alt,
    loading = 'lazy',
    thumbnailWithoutSource = false,
    children,
  }: {
    sources: readonly (string | null | undefined)[];
    youtubeId?: string;
    alt: string;
    loading?: 'eager' | 'lazy';
    thumbnailWithoutSource?: boolean;
    children: Snippet;
  } = $props();

  const candidates = $derived.by(() => {
    const urls = sources.filter((url): url is string => !!url?.trim()).map((url) => url.trim());
    if (
      (urls.length || thumbnailWithoutSource) &&
      youtubeId &&
      /^[a-zA-Z0-9_-]{11}$/.test(youtubeId)
    )
      urls.push(`https://i.ytimg.com/vi/${youtubeId}/hqdefault.jpg`);
    return [...new Set(urls)];
  });
  const sourceKey = $derived(JSON.stringify(candidates));
  // Remember failures only for this set of sources, including across metadata-only updates.
  let failures = $state<{ key: string; urls: string[] }>({ key: '', urls: [] });
  const currentSrc = $derived(
    candidates.find((url) => failures.key !== sourceKey || !failures.urls.includes(url)),
  );

  function failed(event: Event) {
    const image = event.currentTarget as HTMLImageElement;
    if (!image.isConnected) return;
    const src = image.getAttribute('src');
    // A late error from the previous track must not discard the new track's cover.
    if (!src || src !== currentSrc) return;
    failures = {
      key: sourceKey,
      urls: [...(failures.key === sourceKey ? failures.urls : []), src],
    };
  }
</script>

{#if currentSrc}
  {#key currentSrc}
    <img
      src={currentSrc}
      {alt}
      {loading}
      decoding="async"
      referrerpolicy="no-referrer"
      draggable="false"
      onerror={failed}
      class="h-full w-full object-cover transition-opacity duration-200"
    />
  {/key}
{:else}
  {@render children()}
{/if}
