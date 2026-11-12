<script lang="ts">
  import { covers } from '$lib/services/covers';
  import type { Track } from '$lib/types/music';

  let { track, size = 'md' }: { track: Track; size?: 'sm' | 'md' } = $props();
  let coverUrl = $state<string | null>(null);
  let element = $state<HTMLDivElement | null>(null);

  $effect(() => {
    const path = track.youtubeId;
    coverUrl = null;
    if (!element || !path || !track.filePath) return;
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
    : 'h-10 w-10 text-sm'}"
>
  {#if track.coverUrl || coverUrl}
    <img
      src={coverUrl || track.coverUrl || undefined}
      alt={track.title}
      class="h-full w-full object-cover transition-opacity duration-200"
      loading="lazy"
    />
  {:else}
    ♪
  {/if}
</div>
