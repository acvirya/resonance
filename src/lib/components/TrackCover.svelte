<script lang="ts" module>
  // Shared Cache di level modul (berlaku untuk semua 1.425 baris lagu)
  const coverCache = new Map<string, string | null>();
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type { Track } from '$lib/types/music';

  let { track, size = 'md' }: { track: Track; size?: 'sm' | 'md' } = $props();

  let coverUrl = $state<string | null>(null);
  let element = $state<HTMLDivElement | null>(null);

  // Kunci cache berbasis album atau path folder agar lagu dalam 1 album berbagi cover yang sama
  const cacheKey = $derived(
    track.album ? `${track.artist}-${track.album}` : (track.filePath ?? track.id),
  );

  onMount(() => {
    // 1. Jika sudah ada di cache memori, langsung pasang tanpa memanggil Rust!
    if (coverCache.has(cacheKey)) {
      coverUrl = coverCache.get(cacheKey) ?? null;
      return;
    }

    if (!element || !track.filePath || !track.hasEmbeddedCover) {
      return;
    }

    let timer: number | null = null;

    // 2. Gunakan IntersectionObserver: hanya load jika mendekati area layar (rootMargin 150px)
    const observer = new IntersectionObserver(
      (entries) => {
        const entry = entries[0];
        if (entry.isIntersecting) {
          // Debounce 80ms: abaikan jika pengguna scroll secepat kilat melewatinya
          timer = window.setTimeout(async () => {
            if (coverCache.has(cacheKey)) {
              coverUrl = coverCache.get(cacheKey) ?? null;
            } else {
              try {
                const url = await invoke<string | null>('get_track_cover', {
                  filePath: track.filePath,
                });
                coverCache.set(cacheKey, url);
                coverUrl = url;
              } catch {
                coverCache.set(cacheKey, null);
              }
            }
          }, 80);
        } else {
          // Batalkan permintaan jika elemen keluar dari layar sebelum 80ms (fast scroll!)
          if (timer) {
            clearTimeout(timer);
            timer = null;
          }
        }
      },
      { rootMargin: '150px' },
    );

    observer.observe(element);

    return () => {
      observer.disconnect();
      if (timer) clearTimeout(timer);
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
  {#if coverUrl}
    <img
      src={coverUrl}
      alt={track.title}
      class="h-full w-full object-cover transition-opacity duration-200"
      loading="lazy"
    />
  {:else}
    ♪
  {/if}
</div>
