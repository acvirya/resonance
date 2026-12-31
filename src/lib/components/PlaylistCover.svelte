<script lang="ts">
  import { Music, Heart, Star, Headphones, Disc3, Moon, Sun, Flame } from 'lucide-svelte';
  import type { Playlist } from '$lib/stores/playlists.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { playlistColors } from '$lib/stores/playlists.svelte';
  import TrackCover from './TrackCover.svelte';
  let { playlist, size = 64 }: { playlist: Playlist; size?: number } = $props();
  const icons = {
    music: Music,
    heart: Heart,
    star: Star,
    headphones: Headphones,
    disc: Disc3,
    moon: Moon,
    sun: Sun,
    flame: Flame,
  };
  const selected = $derived(playlist.artwork ?? playlist.tracks.find((t) => t.coverUrl || t.filePath));
  const art = $derived(selected && (library.rememberedTrack(selected.id) ?? selected));
  const Icon = $derived(icons[playlist.cover?.icon as keyof typeof icons] ?? Music);
</script>

<div
  class="flex shrink-0 items-center justify-center overflow-hidden rounded-xl text-white shadow-lg [&>div]:h-full [&>div]:w-full"
  style:width={`${size}px`}
  style:height={`${size}px`}
  style:background={playlist.cover &&
  (playlistColors as readonly string[]).includes(playlist.cover.color)
    ? playlist.cover.color
    : '#27272a'}
>
  {#if !playlist.cover && art}<TrackCover track={art} />{:else}<Icon
      style={`width:${size * 0.45}px;height:${size * 0.45}px`}
      strokeWidth={1.6}
    />{/if}
</div>
