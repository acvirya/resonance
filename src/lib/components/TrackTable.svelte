<script lang="ts">
  import { Play, Pause, Clock, Heart, Music2 } from 'lucide-svelte';

  import type { Track } from '$lib/types/music';
  import { player } from '$lib/stores/player.svelte';

  let { tracks = [] }: { tracks: Track[] } = $props();

  // Favorite state sementara untuk mockup
  let favorites = $state<Record<string, boolean>>({});

  function toggleFavorite(id: Track['id']) {
    const key = String(id);
    favorites[key] = !favorites[key];
  }

  function formatTime(seconds: number): string {
    const mins = Math.floor(seconds / 60);
    const secs = Math.floor(seconds % 60);

    return `${mins}:${secs.toString().padStart(2, '0')}`;
  }

  // Variasi warna mockup cover
  const coverStyles = [
    'from-emerald-700 via-teal-800 to-zinc-950',
    'from-indigo-700 via-violet-900 to-zinc-950',
    'from-orange-800 via-rose-900 to-zinc-950',
    'from-sky-700 via-blue-900 to-zinc-950',
  ];
</script>

<div class="w-full select-none">
  <!-- Table Header -->
  <div
    class="grid grid-cols-[2rem_minmax(0,1fr)_auto] items-center gap-3 border-b border-zinc-800/80 px-4 py-3 text-xs font-semibold tracking-wider text-zinc-500 uppercase md:grid-cols-[2rem_minmax(0,2fr)_minmax(0,1fr)_auto] md:gap-4"
  >
    <div class="text-center">#</div>
    <div>Title</div>
    <div class="hidden md:block">Album</div>
    <div class="flex items-center justify-end pr-2">
      <Clock class="h-3.5 w-3.5" />
    </div>
  </div>

  <!-- Track List -->
  <div class="mt-1 divide-y divide-zinc-900/40">
    {#each tracks as track, index (track.id)}
      {@const isCurrentTrack = player.currentTrack?.id === track.id}
      {@const isCurrentPlaying = isCurrentTrack && player.isPlaying}
      {@const isFavorite = !!favorites[String(track.id)]}

      <div
        class="group relative grid grid-cols-[2rem_minmax(0,1fr)_auto] items-center gap-3 rounded-lg px-4 py-2 text-sm transition-colors duration-150 md:grid-cols-[2rem_minmax(0,2fr)_minmax(0,1fr)_auto] md:gap-4 {isCurrentTrack
          ? 'bg-zinc-800/60'
          : 'hover:bg-zinc-900/70'}"
      >
        <!-- Clickable Row -->
        <button
          type="button"
          onclick={() => player.playTrack(track)}
          aria-label={`Play ${track.title}`}
          class="absolute inset-0 z-0 cursor-pointer rounded-lg focus-visible:outline-2 focus-visible:outline-emerald-400"
        ></button>

        <!-- Column 1: Number / Play Indicator -->
        <div
          class="pointer-events-none relative z-10 flex w-8 items-center justify-center font-mono text-xs text-zinc-500"
        >
          <div class="hidden group-hover:flex">
            {#if isCurrentPlaying}
              <Pause class="h-3.5 w-3.5 fill-current text-emerald-400" />
            {:else}
              <Play class="h-3.5 w-3.5 fill-current text-white" />
            {/if}
          </div>

          <div class="group-hover:hidden">
            {#if isCurrentPlaying}
              <span class="animate-pulse font-bold text-emerald-400"> ▶ </span>
            {:else}
              <span class={isCurrentTrack ? 'font-bold text-emerald-400' : ''}>
                {index + 1}
              </span>
            {/if}
          </div>
        </div>

        <!-- Column 2: Cover + Favorite + Track -->
        <div class="pointer-events-none relative z-10 flex min-w-0 items-center gap-3">
          <!-- Mockup Album Cover -->
          <div
            class={`relative flex h-10 w-10 shrink-0 items-center justify-center overflow-hidden rounded-md bg-linear-to-br ${coverStyles[index % coverStyles.length]}`}
          >
            <!-- Abstract cover decoration -->
            <div class="absolute -top-3 -right-3 h-8 w-8 rounded-full bg-white/15 blur-sm"></div>
            <div class="absolute -bottom-4 -left-4 h-9 w-9 rounded-full bg-black/20 blur-sm"></div>

            <Music2 class="relative h-5 w-5 text-white/80" strokeWidth={1.5} />
          </div>

          <!-- Favorite Heart -->
          <button
            type="button"
            onclick={() => toggleFavorite(track.id)}
            aria-label={isFavorite
              ? `Remove ${track.title} from favorites`
              : `Add ${track.title} to favorites`}
            aria-pressed={isFavorite}
            title={isFavorite ? 'Remove from favorites' : 'Add to favorites'}
            class={`pointer-events-auto flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-full transition-all duration-200 active:scale-90 ${
              isFavorite ? 'text-emerald-400' : 'text-zinc-600 hover:text-zinc-200'
            }`}
          >
            <Heart
              class="h-4.25 w-4.25"
              strokeWidth={1.8}
              fill={isFavorite ? 'currentColor' : 'none'}
            />
          </button>

          <!-- Track Title & Artist -->
          <div class="min-w-0 flex-1">
            <div
              class="truncate text-[13px] font-medium {isCurrentTrack
                ? 'text-emerald-400'
                : 'text-zinc-100'}"
            >
              {track.title}
            </div>

            <div class="mt-0.5 truncate text-xs text-zinc-500">
              {track.artist ?? 'Unknown Artist'}
            </div>
          </div>
        </div>

        <!-- Column 3: Album -->
        <div
          class="pointer-events-none relative z-10 hidden min-w-0 truncate pr-4 text-xs text-zinc-400 md:block"
        >
          {track.album}
        </div>

        <!-- Column 4: Duration -->
        <div
          class="pointer-events-none relative z-10 flex items-center justify-end pr-2 font-mono text-xs text-zinc-500 tabular-nums"
        >
          {formatTime(track.duration)}
        </div>
      </div>
    {/each}
  </div>
</div>
