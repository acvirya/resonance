<script lang="ts">
  import { ChevronRight, UserRound } from 'lucide-svelte';
  import ArtworkImage from '$lib/components/ArtworkImage.svelte';
  import type { OnlineArtist } from '$lib/stores/artist-search.svelte';
  let { artists, subscribed }: { artists: OnlineArtist[]; subscribed: Set<string> } = $props();
</script>

<ul class="grid min-w-0 gap-2 md:grid-cols-2 xl:grid-cols-3">
  {#each artists as artist (artist.id)}
    <li class="min-w-0">
      <a
        href={`/explore/artist/${artist.id}${artist.source === 'youtubeMusic' ? '?source=music' : ''}`}
        class="flex min-w-0 items-center gap-3 rounded-lg px-2 py-3 hover:bg-zinc-900 focus-visible:bg-zinc-900"
      >
        <span
          class="flex size-11 shrink-0 items-center justify-center overflow-hidden rounded-full bg-zinc-800 text-zinc-400"
        >
          <ArtworkImage sources={[artist.avatarUrl]} alt="">
            <UserRound class="size-5" aria-hidden="true" />
          </ArtworkImage>
        </span>
        <span class="min-w-0 flex-1">
          <span class="block truncate text-sm font-medium" title={artist.name}>{artist.name}</span>
          <span class="block text-xs text-zinc-400"
            >{artist.source === 'youtubeMusic' ? 'YouTube Music' : 'YouTube'}</span
          >
        </span>
        {#if subscribed.has(artist.id)}
          <span class="text-xs text-emerald-300">Subscribed</span>
        {/if}
        <ChevronRight class="size-4 shrink-0 text-zinc-500" aria-hidden="true" />
      </a>
    </li>
  {/each}
</ul>
