<script lang="ts">
  import {
    Play,
    Pause,
    SkipBack,
    SkipForward,
    Shuffle,
    Repeat,
    Repeat1,
    Heart,
    Volume2,
    VolumeX,
    ListMusic,
  } from 'lucide-svelte';
  import { invoke } from '@tauri-apps/api/core';
  import { player } from '$lib/stores/player.svelte';
  import { queue } from '$lib/stores/queue.svelte';
  import type { Track } from '$lib/types/music';
  import { library } from '$lib/stores/library.svelte';

  let isFavorite = $derived(
    queue.currentTrack !== null && library.isFavorite(queue.currentTrack.id),
  );

  let isScrubbing = $state(false);
  let scrubTime = $state(0);
  let scrubTrack: Track | null = null;
  let displayTime = $derived(isScrubbing ? scrubTime : player.currentTime);
  let duration = $derived.by(() => {
    const seconds = queue.currentTrack?.duration;
    return typeof seconds === 'number' && Number.isFinite(seconds) && seconds > 0 ? seconds : 0;
  });
  let seekMax = $derived(Math.max(1, duration));
  let seekProgress = $derived(Math.min(100, Math.max(0, (displayTime / seekMax) * 100)));
  let previousVolume = $state(80);
  let currentCoverUrl = $state<string | null>(null);

  let canPlay = $derived(queue.canPlay);

  $effect(() => {
    const track = queue.currentTrack;
    let active = true;
    currentCoverUrl = null;
    cancelScrub();

    if (track?.filePath && track.hasEmbeddedCover) {
      invoke<string | null>('get_track_cover', { filePath: track.filePath })
        .then((url) => {
          if (active) currentCoverUrl = url;
        })
        .catch((error) => {
          if (active) console.error('Gagal mengambil cover:', error);
        });
    }

    return () => {
      active = false;
    };
  });

  function toggleFavorite(): void {
    const id = queue.currentTrack?.id;
    if (id) library.toggleFavorite(id);
  }

  function toggleMute(): void {
    if (player.volume === 0) {
      player.setVolume(previousVolume > 0 ? previousVolume : 80);
    } else {
      previousVolume = player.volume;
      player.setVolume(0);
    }
  }

  function handleVolumeInput(event: Event): void {
    const value = Number((event.currentTarget as HTMLInputElement).value);
    if (value > 0) previousVolume = value;
    player.setVolume(value);
  }

  function sameTrack(a: Track | null, b: Track | null): boolean {
    return !!a && !!b && a.id === b.id && a.source === b.source && a.filePath === b.filePath;
  }

  function handleScrubInput(event: Event): void {
    if (!isScrubbing) scrubTrack = queue.currentTrack;
    isScrubbing = true;
    scrubTime = Number((event.currentTarget as HTMLInputElement).value);
  }

  function cancelScrub(): void {
    isScrubbing = false;
    scrubTrack = null;
  }

  function commitScrub(event: Event): void {
    if (!isScrubbing) return;
    const seconds = Number((event.currentTarget as HTMLInputElement).value);
    const expectedTrack = scrubTrack;
    const canCommit = sameTrack(queue.currentTrack, expectedTrack);
    cancelScrub();
    if (canCommit && Number.isFinite(seconds)) {
      void queue.seek(seconds, expectedTrack);
    }
  }

  function formatTime(seconds: number): string {
    if (!Number.isFinite(seconds) || seconds < 0) return '0:00';
    const mins = Math.floor(seconds / 60);
    const secs = Math.floor(seconds % 60);
    return `${mins}:${secs.toString().padStart(2, '0')}`;
  }
</script>

<footer
  class="grid min-h-20 w-full grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 gap-y-3 border-t border-zinc-800 bg-zinc-950/95 px-4 py-3 backdrop-blur-xl select-none lg:h-20 lg:grid-cols-[minmax(0,1fr)_minmax(320px,1.4fr)_minmax(0,1fr)] lg:px-6 lg:py-0"
>
  <!-- LEFT: Track Information -->
  <div class="flex min-w-0 items-center gap-3">
    <div
      class="flex h-11 w-11 shrink-0 items-center justify-center overflow-hidden rounded-md bg-linear-to-br from-emerald-700 via-teal-800 to-zinc-900 text-lg text-emerald-100 shadow-md"
    >
      {#if currentCoverUrl}
        <img src={currentCoverUrl} alt="Album art" class="h-full w-full object-cover" />
      {:else}
        ♪
      {/if}
    </div>

    <div class="min-w-0">
      <h3 class="truncate text-[13px] font-semibold text-zinc-100">
        {queue.currentTrack?.title ?? 'No Track Selected'}
      </h3>
      <p class="mt-0.5 truncate text-[11px] text-zinc-500">
        {queue.currentTrack
          ? `${queue.currentTrack.artist ?? 'Unknown Artist'} • ${queue.currentTrack.album ?? 'Single'}`
          : 'Select a track to play'}
      </p>
    </div>

    <button
      onclick={toggleFavorite}
      disabled={!queue.currentTrack}
      aria-label={isFavorite ? 'Remove from favorites' : 'Add to favorites'}
      aria-pressed={isFavorite}
      title={isFavorite ? 'Remove from favorites' : 'Add to favorites'}
      class={`ml-1 flex h-8 w-8 shrink-0 items-center justify-center rounded-full transition-colors disabled:opacity-40 ${
        isFavorite ? 'text-emerald-400' : 'text-zinc-500 hover:text-zinc-200'
      }`}
    >
      <Heart class="h-4.25 w-4.25" fill={isFavorite ? 'currentColor' : 'none'} strokeWidth={1.8} />
    </button>
  </div>

  <!-- CENTER: Playback & Progress -->
  <div
    class="col-span-2 row-start-2 flex w-full max-w-xl min-w-0 flex-col items-center gap-2 justify-self-center lg:col-span-1 lg:col-start-2 lg:row-start-1"
  >
    <div class="flex items-center gap-5">
      <button
        onclick={() => void queue.playPrevious()}
        disabled={player.isLoading || queue.isNavigating || !queue.currentTrack}
        title="Previous"
        aria-label="Previous"
        class="text-zinc-400 transition-colors hover:text-white disabled:cursor-not-allowed disabled:opacity-40"
      >
        <SkipBack class="h-4.5 w-4.5 fill-current" />
      </button>

      <button
        onclick={() => void queue.togglePlay()}
        disabled={player.isLoading || queue.isNavigating || !canPlay}
        title={player.isPlaying ? 'Pause' : 'Play'}
        aria-label={player.isPlaying ? 'Pause' : 'Play'}
        class="text-zinc-100 disabled:cursor-not-allowed disabled:opacity-40"
      >
        {#if player.isPlaying}
          <Pause class="h-4.25 w-4.25 fill-current" />
        {:else}
          <Play class="ml-0.5 h-4.25 w-4.25 fill-current" />
        {/if}
      </button>

      <button
        onclick={() => void queue.playNext()}
        disabled={player.isLoading || queue.isNavigating || !canPlay}
        title="Next"
        aria-label="Next"
        class="text-zinc-400 transition-colors hover:text-white disabled:cursor-not-allowed disabled:opacity-40"
      >
        <SkipForward class="h-4.5 w-4.5 fill-current" />
      </button>
    </div>

    <div class="flex w-full items-center gap-3">
      <span class="w-9 text-right font-mono text-[10px] text-zinc-500 tabular-nums">
        {formatTime(displayTime)}
      </span>

      <input
        type="range"
        min="0"
        max={seekMax}
        disabled={player.isLoading || queue.isNavigating || !queue.currentTrack || duration <= 0}
        step="1"
        value={Math.max(0, Math.min(displayTime, seekMax))}
        oninput={handleScrubInput}
        onchange={commitScrub}
        onpointercancel={cancelScrub}
        onblur={commitScrub}
        aria-label="Track progress"
        class="player-slider w-full min-w-0 flex-1 disabled:cursor-not-allowed disabled:opacity-50"
        style={`--progress: ${seekProgress}%; --fill-color: #34d399;`}
      />

      <span class="w-9 font-mono text-[10px] text-zinc-500 tabular-nums">
        {formatTime(duration)}
      </span>
    </div>

    {#if player.error}
      <p class="max-w-full truncate text-[10px] text-rose-400" role="status" title={player.error}>
        {player.error}
      </p>
    {/if}
  </div>

  <!-- RIGHT: Playback Options & Volume -->
  <div class="col-start-2 row-start-1 flex min-w-0 items-center justify-end gap-3 lg:col-start-3">
    <button
      onclick={() => queue.toggleShuffle()}
      title={queue.isShuffled ? 'Shuffle on' : 'Shuffle off'}
      aria-label={queue.isShuffled ? 'Shuffle on' : 'Shuffle off'}
      aria-pressed={queue.isShuffled}
      class={`flex h-8 w-8 shrink-0 items-center justify-center rounded-full transition-colors ${
        queue.isShuffled ? 'text-emerald-400' : 'text-zinc-500 hover:text-zinc-200'
      }`}
    >
      <Shuffle class="h-4.25 w-4.25" strokeWidth={1.8} />
    </button>

    <button
      onclick={() => queue.cycleRepeat()}
      title={queue.repeatMode === 'off'
        ? 'Repeat off'
        : queue.repeatMode === 'queue'
          ? 'Repeat queue'
          : 'Repeat one'}
      aria-label={queue.repeatMode === 'off'
        ? 'Repeat off'
        : queue.repeatMode === 'queue'
          ? 'Repeat queue'
          : 'Repeat one'}
      class={`flex h-8 w-8 shrink-0 items-center justify-center rounded-full transition-colors ${
        queue.repeatMode !== 'off' ? 'text-emerald-400' : 'text-zinc-500 hover:text-zinc-200'
      }`}
    >
      {#if queue.repeatMode === 'one'}
        <Repeat1 class="h-4.25 w-4.25" strokeWidth={1.8} />
      {:else}
        <Repeat class="h-4.25 w-4.25" strokeWidth={1.8} />
      {/if}
    </button>

    <div class="flex items-center gap-2">
      <button
        onclick={toggleMute}
        title={player.volume === 0 ? 'Unmute' : 'Mute'}
        aria-label={player.volume === 0 ? 'Unmute' : 'Mute'}
        class="flex h-8 w-8 shrink-0 items-center justify-center text-zinc-500 transition-colors hover:text-zinc-200"
      >
        {#if player.volume === 0}
          <VolumeX class="h-4.25 w-4.25" strokeWidth={1.8} />
        {:else}
          <Volume2 class="h-4.25 w-4.25" strokeWidth={1.8} />
        {/if}
      </button>

      <input
        type="range"
        min="0"
        max="100"
        step="1"
        value={player.volume}
        oninput={handleVolumeInput}
        aria-label="Volume"
        class="player-slider hidden w-20 sm:block lg:w-24"
        style={`--progress: ${player.volume}%; --fill-color: #a1a1aa;`}
      />

      <!-- Tombol Toggle Queue Drawer -->
      <button
        onclick={() => queue.toggleDrawer()}
        title="Queue"
        aria-label="Toggle Queue"
        aria-pressed={queue.isDrawerOpen}
        class={`flex h-8 w-8 shrink-0 items-center justify-center rounded-full transition-colors ${
          queue.isDrawerOpen
            ? 'bg-emerald-500/10 text-emerald-400'
            : 'text-zinc-500 hover:text-zinc-200'
        }`}
      >
        <ListMusic class="h-4.25 w-4.25" strokeWidth={1.8} />
      </button>
    </div>
  </div>
</footer>

<style>
  .player-slider {
    -webkit-appearance: none;
    appearance: none;
    height: 4px;
    border: none;
    border-radius: 9999px;
    outline: none;
    cursor: pointer;
    background: linear-gradient(
      to right,
      var(--fill-color, #34d399) 0%,
      var(--fill-color, #34d399) var(--progress),
      #3f3f46 var(--progress),
      #3f3f46 100%
    );
  }

  .player-slider::-webkit-slider-runnable-track {
    height: 4px;
    border: none;
    background: transparent;
  }

  .player-slider::-webkit-slider-thumb {
    -webkit-appearance: none;
    appearance: none;
    width: 9px;
    height: 9px;
    margin-top: -2.5px;
    border: none;
    border-radius: 50%;
    background: #fafafa;
    opacity: 0;
    transition: opacity 150ms ease;
  }

  .player-slider::-moz-range-track {
    height: 4px;
    border: none;
    background: transparent;
  }

  .player-slider::-moz-range-thumb {
    width: 9px;
    height: 9px;
    border: none;
    border-radius: 50%;
    background: #fafafa;
    opacity: 0;
    transition: opacity 150ms ease;
  }

  .player-slider:hover::-webkit-slider-thumb,
  .player-slider:active::-webkit-slider-thumb,
  .player-slider:focus-visible::-webkit-slider-thumb {
    opacity: 1;
  }

  .player-slider:hover::-moz-range-thumb,
  .player-slider:active::-moz-range-thumb,
  .player-slider:focus-visible::-moz-range-thumb {
    opacity: 1;
  }

  .player-slider:focus-visible {
    outline: 2px solid #34d399;
    outline-offset: 5px;
  }
</style>
