<script lang="ts">
  import {
    Clock,
    Heart,
    Loader2,
    Music2,
    Pause,
    Play,
    CornerDownRight,
    ListPlus,
  } from 'lucide-svelte';

  import { contextMenu } from '$lib/stores/contextMenu.svelte';

  import type { Track } from '$lib/types/music';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { player } from '$lib/stores/player.svelte';
  import { queue } from '$lib/stores/queue.svelte';

  let { tracks = [] }: { tracks?: Track[] } = $props();

  // Samakan identitas track dengan PlayerStore: ID, source, dan filePath.
  function isCurrentTrack(track: Track): boolean {
    const current = queue.currentTrack;
    return (
      current !== null &&
      current.id === track.id &&
      current.source === track.source &&
      current.filePath === track.filePath
    );
  }

  // Pada versi saat ini, hanya audio lokal dengan filePath yang dapat dimainkan.
  function isPlayable(track: Track): boolean {
    return (
      track.source === 'local' &&
      typeof track.filePath === 'string' &&
      track.filePath.trim().length > 0
    );
  }

  // Mengklik track yang sedang aktif = pause/resume, bukan memuat ulang dari awal.
  function handlePlay(track: Track): void {
    if (player.isLoading || queue.isNavigating || !isPlayable(track)) return;
    if (isCurrentTrack(track)) {
      void queue.togglePlay();
    } else {
      // Reset antrean lama dan langsung mulai putar lagu ini!
      void queue.playTrackSolo(track);
    }
  }

  function formatTime(seconds: number): string {
    if (!Number.isFinite(seconds) || seconds < 0) return '0:00';

    const total = Math.floor(seconds);
    const minutes = Math.floor(total / 60);
    const remainingSeconds = total % 60;
    return `${minutes}:${String(remainingSeconds).padStart(2, '0')}`;
  }

  function handleContextMenu(event: MouseEvent, track: Track): void {
    if (!isPlayable(track)) return;
    contextMenu.open(event, [
      {
        label: 'Queue Next',
        icon: CornerDownRight,
        action: () => queue.queueNext(track),
      },
      {
        label: 'Queue Last',
        icon: ListPlus,
        action: () => queue.queueLast(track),
      },
    ]);
  }
</script>

<div class="w-full select-none">
  <!-- Header tetap ringan karena ini list dengan tampilan mirip tabel. -->
  <div
    class="grid grid-cols-[2rem_minmax(0,1fr)_auto] items-center gap-3 border-b border-zinc-800/80 px-4 py-3 text-xs font-semibold tracking-wider text-zinc-500 uppercase md:grid-cols-[2rem_minmax(0,2fr)_minmax(0,1fr)_auto] md:gap-4"
  >
    <span class="text-center">#</span>
    <span>Title</span>
    <span class="hidden md:block">Album</span>
    <span class="flex items-center justify-end pr-2" title="Duration">
      <span class="sr-only">Duration</span>
      <Clock class="h-3.5 w-3.5" aria-hidden="true" />
    </span>
  </div>

  {#if player.isLoading || queue.isNavigating}
    <div role="status" class="flex items-center gap-2 px-4 py-2 text-xs text-zinc-400">
      <Loader2 class="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
      Menyiapkan audio...
    </div>
  {/if}

  <div
    role="list"
    aria-label="Track list"
    aria-busy={player.isLoading || queue.isNavigating}
    class="mt-1 divide-y divide-zinc-900/40"
  >
    {#each tracks as track, index (track.id)}
      {@const current = isCurrentTrack(track)}
      {@const playing = current && player.isPlaying && player.isLoaded(track)}
      {@const playable = isPlayable(track)}
      {@const favorite = library.isFavorite(track.id)}
      {@const name = track.title?.trim() || 'Untitled track'}
      {@const playLabel = current ? (playing ? `Pause ${name}` : `Resume ${name}`) : `Play ${name}`}

      <div
        role="listitem"
        class={`group relative isolate grid grid-cols-[2rem_minmax(0,1fr)_auto] items-center gap-3 rounded-lg px-4 py-2 text-sm transition-colors duration-150 md:grid-cols-[2rem_minmax(0,2fr)_minmax(0,1fr)_auto] md:gap-4 ${current ? 'bg-zinc-800/60' : 'hover:bg-zinc-900/70'}`}
      >
        <!-- Tombol playback mencakup baris, tetapi bukan parent tombol favorite. -->
        <button
          role="row"
          type="button"
          tabindex="0"
          onclick={() => handlePlay(track)}
          oncontextmenu={(e) => handleContextMenu(e, track)}
          disabled={player.isLoading || queue.isNavigating || !playable}
          aria-label={playable ? playLabel : `${name} tidak dapat diputar`}
          title={playable ? playLabel : 'Track tidak memiliki file audio lokal yang valid'}
          class="absolute inset-0 z-0 cursor-pointer rounded-lg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-emerald-400 disabled:cursor-not-allowed"
        ></button>

        <!-- Kolom nomor, ikon play/pause muncul ketika hover atau fokus. -->
        <div
          class="pointer-events-none relative z-10 flex w-8 items-center justify-center font-mono text-xs text-zinc-500"
          aria-hidden="true"
        >
          {#if playable && !player.isLoading && !queue.isNavigating}
            <div class="hidden group-focus-within:flex group-hover:flex">
              {#if playing}
                <Pause class="h-3.5 w-3.5 fill-current text-emerald-400" />
              {:else}
                <Play class="h-3.5 w-3.5 fill-current text-zinc-100" />
              {/if}
            </div>
          {/if}

          <div
            class={playable && !player.isLoading && !queue.isNavigating
              ? 'group-focus-within:hidden group-hover:hidden'
              : ''}
          >
            {#if playing}
              <span class="animate-pulse font-bold text-emerald-400">▶</span>
            {:else}
              <span class={current ? 'font-bold text-emerald-400' : ''}>{index + 1}</span>
            {/if}
          </div>
        </div>

        <!-- Informasi utama. Hanya tombol favorite yang menangkap pointer. -->
        <div class="pointer-events-none relative z-10 flex min-w-0 items-center gap-3">
          <button
            type="button"
            onclick={() => library.toggleFavorite(track.id)}
            aria-label={favorite ? `Remove ${name} from favorites` : `Add ${name} to favorites`}
            aria-pressed={favorite}
            title={favorite ? 'Remove from favorites' : 'Add to favorites'}
            class={`pointer-events-auto flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-full transition-all duration-200 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-emerald-400 active:scale-90 ${favorite ? 'text-emerald-400' : 'text-zinc-600 hover:text-zinc-200'}`}
          >
            <Heart
              class="h-4.25 w-4.25"
              strokeWidth={1.8}
              fill={favorite ? 'currentColor' : 'none'}
              aria-hidden="true"
            />
          </button>

          <!-- Tetap gunakan TrackCover yang sudah ada. -->
          <TrackCover {track} size="sm" />

          <div class="min-w-0 flex-1">
            <div
              class={`truncate text-[13px] font-medium ${current ? 'text-emerald-400' : 'text-zinc-100'}`}
            >
              {name}
            </div>
            <div class="mt-0.5 truncate text-xs text-zinc-500">
              {track.artist?.trim() || 'Unknown Artist'}
              {#if !playable}
                <span class="text-amber-500/80"> · Tidak dapat diputar</span>
              {/if}
            </div>
          </div>
        </div>

        <div
          class="pointer-events-none relative z-10 hidden min-w-0 truncate pr-4 text-xs text-zinc-400 md:block"
        >
          {track.album?.trim() || '—'}
        </div>

        <div
          class="pointer-events-none relative z-10 flex items-center justify-end pr-2 font-mono text-xs text-zinc-500 tabular-nums"
        >
          {formatTime(track.duration)}
        </div>
      </div>
    {:else}
      <div
        class="flex flex-col items-center justify-center gap-2 px-4 py-12 text-center text-zinc-500"
      >
        <Music2 class="h-7 w-7" aria-hidden="true" />
        <p class="text-xs">Tidak ada track untuk ditampilkan.</p>
      </div>
    {/each}
  </div>
</div>
