<script lang="ts">
  import { covers } from '$lib/services/covers';
  import type { TrackArtwork } from '$lib/types/music';
  import ArtworkImage from './ArtworkImage.svelte';

  let {
    track,
    size = 'md',
    hasLocalCover,
    thumbnailWithoutSource = false,
  }: {
    track: TrackArtwork;
    hasLocalCover?: boolean;
    size?: 'sm' | 'md' | 'fill';
    thumbnailWithoutSource?: boolean;
  } = $props();
  const lookupLocal = $derived(hasLocalCover ?? track.hasLocalCover ?? !!track.filePath);
  let coverUrl = $state<string | null>();
  let element = $state<HTMLDivElement | null>(null);

  $effect(() => {
    const path = track.youtubeId;
    coverUrl = undefined;
    if (!element || !path || !lookupLocal) return;
    const abort = new AbortController();
    let timer: ReturnType<typeof setTimeout> | undefined;
    const observer = new IntersectionObserver(
      ([entry]) => {
        clearTimeout(timer);
        if (entry.isIntersecting) {
          timer = setTimeout(async () => {
            observer.disconnect();
            const url = await covers.load(path, abort.signal);
            if (!abort.signal.aborted) coverUrl = url;
          }, 80);
        }
      },
      { rootMargin: '150px' },
    );
    observer.observe(element);
    return () => {
      abort.abort();
      observer.disconnect();
      clearTimeout(timer);
    };
  });
</script>

<div
  bind:this={element}
  class="flex shrink-0 items-center justify-center overflow-hidden rounded-md bg-linear-to-br from-zinc-800 to-zinc-900 text-zinc-500 shadow-xs {size ===
  'sm'
    ? 'h-8 w-8 text-xs'
    : size === 'fill' ? 'size-full text-2xl' : 'h-10 w-10 text-sm'}"
>
  <ArtworkImage
    sources={[coverUrl, track.coverUrl]}
    youtubeId={track.youtubeId}
    alt={track.title}
    thumbnailWithoutSource={thumbnailWithoutSource && (!lookupLocal || coverUrl === null)}
  >
    ♪
  </ArtworkImage>
</div>
