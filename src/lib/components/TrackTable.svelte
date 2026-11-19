<script lang="ts">
  import { onDestroy, type Snippet } from 'svelte';
  import { TrackSelection } from '$lib/stores/track-selection.svelte';
  import TrackSelectionBar from './TrackSelectionBar.svelte';
  import { MoreHorizontal, Heart, Pause, Check } from 'lucide-svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { downloads } from '$lib/stores/downloads.svelte';
  import { trackMenu } from '$lib/services/track-actions';

  import { isPlayable } from '$lib/services/tracks';
  import type { Track } from '$lib/types/music';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import TrackAvailability from '$lib/components/TrackAvailability.svelte';
  import VirtualList from '$lib/components/VirtualList.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { player } from '$lib/stores/player.svelte';
  import { queue } from '$lib/stores/queue.svelte';

  let {
    tracks = [],
    onRemove,
    onDownload = (track: Track) => void downloads.start(track).catch((error) => toasts.show(error)),
    indexOffset = 0,
    resetKey,
    playlistId,
    controls,
  }: {
    playlistId?: string;
    indexOffset?: number;
    resetKey?: string | number;
    tracks?: Track[];
    onRemove?: (index: number) => void;
    onDownload?: (track: Track) => void;
    controls?: Snippet;
  } = $props();

  const selection = new TrackSelection();
  let stickyHeader = $state<HTMLDivElement>();
  let longPress:
    | {
        pointerId: number;
        pointerType: string;
        x: number;
        y: number;
        timer: ReturnType<typeof setTimeout>;
      }
    | undefined;
  let suppressClick = false;
  $effect(() => {
    resetKey;
    cancelPress();
    selection.clear();
  });
  $effect(() => {
    selection.retain(tracks.map((t) => t.id));
  });
  onDestroy(cancelPress);
  function clickTrack(event: MouseEvent, track: Track) {
    if (suppressClick && event.detail > 0) {
      suppressClick = false;
      event.preventDefault();
      return;
    }
    if (selection.active || event.ctrlKey || event.metaKey || event.shiftKey) {
      selection.select(
        track.id,
        tracks.map((t) => t.id),
        event.shiftKey,
        event.ctrlKey || event.metaKey,
      );
    } else handlePlay(track);
  }
  function selectTrack(track: Track) {
    selection.include(
      track.id,
      tracks.map((t) => t.id),
    );
  }
  function cancelPress(event?: PointerEvent) {
    if (!longPress || (event && event.pointerId !== longPress.pointerId)) return;
    clearTimeout(longPress.timer);
    longPress = undefined;
  }
  function press(event: PointerEvent, track: Track) {
    if (!event.isPrimary || event.button !== 0) return;
    cancelPress();
    suppressClick = false;
    longPress = {
      pointerId: event.pointerId,
      pointerType: event.pointerType,
      x: event.clientX,
      y: event.clientY,
      timer: setTimeout(() => {
        selectTrack(track);
        suppressClick = true;
      }, 500),
    };
  }
  function move(event: PointerEvent) {
    if (longPress && Math.hypot(event.clientX - longPress.x, event.clientY - longPress.y) > 10)
      cancelPress(event);
  }
  function selectionKey(event: KeyboardEvent) {
    if (event.target instanceof HTMLInputElement) return;
    if (event.key === 'Escape' && selection.active) {
      event.stopPropagation();
      selection.clear();
    }
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'a' && selection.active) {
      event.preventDefault();
      selection.all(tracks.map((t) => t.id));
    }
  }
  // Identitas tetap sama setelah audio online tersedia secara offline.
  function isCurrentTrack(track: Track): boolean {
    const current = queue.currentTrack;
    return current !== null && current.id === track.id && current.youtubeId === track.youtubeId;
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

  function handleContextMenu(event: MouseEvent, track: Track, index: number): void {
    trackMenu(event, track, {
      onDownload,
      onRemove: onRemove ? () => onRemove?.(index) : undefined,
      onSelect: () => selectTrack(track),
    });
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="w-full min-w-0 select-none" onkeydown={selectionKey}>
  <div bind:this={stickyHeader} class="track-table-header sticky z-20 bg-zinc-950">
    {@render controls?.()}
    {#if tracks.length}
      {#if selection.active}<TrackSelectionBar {selection} {tracks} {playlistId} />{/if}
      <div
        role="group"
        aria-label="Track columns"
        class="track-grid items-center border-b border-zinc-800 px-2 py-2 text-[11px] font-semibold tracking-widest text-zinc-500 uppercase sm:px-3"
      >
        <span class="hidden text-center sm:block">#</span><span>Title</span><span
          class="hidden lg:block">Album</span
        ><span class="text-right">Actions</span>
      </div>
    {/if}
  </div>
  {#if tracks.length}
    <div class="mt-1" aria-busy={player.isLoading || queue.isNavigating}>
      <VirtualList
        {resetKey}
        items={tracks}
        rowHeight={64}
        getKey={(track) => track.id}
        label="Track list"
        pageScroll
        {stickyHeader}
      >
        {#snippet children(track, index)}
          {@const current = isCurrentTrack(track)}
          {@const playing = current && player.isPlaying && player.isLoaded(track)}
          {@const playable = isPlayable(track)}
          {@const favorite = library.isFavorite(track.id, track)}
          {@const name = track.title?.trim() || 'Untitled track'}
          {@const playLabel = current
            ? playing
              ? `Pause ${name}`
              : `Resume ${name}`
            : `Play ${name}`}
          <div
            class="track-grid group relative isolate h-full items-center rounded-xl border-b border-zinc-900/50 px-2 text-sm sm:px-3 {selection.ids.has(
              track.id,
            )
              ? 'bg-emerald-400/10 ring-1 ring-emerald-400/30 ring-inset'
              : current
                ? 'bg-emerald-400/5'
                : 'hover:bg-zinc-900/70'}"
          >
            <button
              role="row"
              data-row-focus
              type="button"
              onclick={(e) => clickTrack(e, track)}
              onpointerdown={(e) => press(e, track)}
              onpointermove={move}
              onpointerup={cancelPress}
              onpointercancel={cancelPress}
              onpointerleave={cancelPress}
              oncontextmenu={(e) => {
                if (
                  longPress?.pointerType === 'touch' ||
                  (e instanceof PointerEvent && e.pointerType === 'touch')
                ) {
                  e.preventDefault();
                  e.stopPropagation();
                } else handleContextMenu(e, track, index);
              }}
              aria-selected={selection.active ? selection.ids.has(track.id) : undefined}
              aria-label={playable ? playLabel : `${name} tidak dapat diputar`}
              title={playLabel}
              class="absolute inset-0 z-0 rounded-xl"
            ></button>
            <div
              class="pointer-events-none relative z-10 hidden items-center justify-center font-mono text-xs text-zinc-500 sm:flex"
              aria-hidden="true"
            >
              {#if selection.active}{#if selection.ids.has(track.id)}<Check
                    class="h-4 w-4 text-emerald-400"
                  />{:else}<span class="h-4 w-4 rounded border border-zinc-600"
                  ></span>{/if}{:else if playing}<Pause
                  class="h-4 w-4 text-emerald-400"
                />{:else}<span>{indexOffset + index + 1}</span>{/if}
            </div>
            <div
              class="pointer-events-none relative z-10 flex min-w-0 items-center gap-2.5 sm:gap-3"
            >
              <TrackCover {track} size="sm" />
              <div class="min-w-0 flex-1">
                <p
                  class="flex min-w-0 items-start gap-1 text-[13px] font-medium {current
                    ? 'text-emerald-300'
                    : 'text-zinc-100'}"
                >
                  <span class="min-w-0 truncate">{name}</span>
                  <TrackAvailability {track} />
                </p>
                <p class="mt-1 truncate text-xs text-zinc-500">
                  {track.artist?.trim() || 'Unknown Artist'}{#if !playable}<span
                      class="text-amber-400"
                    >
                      · Sumber tidak tersedia</span
                    >{/if}
                </p>
              </div>
            </div>
            <div
              class="pointer-events-none relative z-10 hidden min-w-0 truncate text-xs text-zinc-400 lg:block"
            >
              {track.album?.trim() || '—'}
            </div>
            <div class="relative z-10 flex shrink-0 items-center justify-end">
              <span
                class="pointer-events-none mr-3 hidden w-10 text-right font-mono text-[11px] text-zinc-500 sm:block"
                >{formatTime(track.duration)}</span
              >
              <button
                type="button"
                onclick={() => library.toggleFavorite(track.id, track)}
                aria-label={favorite ? `Remove ${name} from favorites` : `Add ${name} to favorites`}
                aria-pressed={favorite}
                title="Favorite"
                class="icon-button"
                class:text-emerald-400={favorite}
                ><Heart class="h-4 w-4" fill={favorite ? 'currentColor' : 'none'} /></button
              >
              <button
                type="button"
                onclick={(e) => handleContextMenu(e, track, index)}
                aria-label={`Actions for ${name}`}
                aria-haspopup="menu"
                title="Track actions"
                class="icon-button"><MoreHorizontal class="h-5 w-5" /></button
              >
            </div>
          </div>
        {/snippet}
      </VirtualList>
    </div>
  {/if}
</div>

<style>
  .track-table-header {
    top: var(--page-header-height, 0px);
  }
  .track-grid {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 88px;
    gap: 8px;
  }
  @media (min-width: 640px) {
    .track-grid {
      grid-template-columns: 28px minmax(0, 1fr) 140px;
      gap: 12px;
    }
  }
  @media (min-width: 1024px) {
    .track-grid {
      grid-template-columns: 28px minmax(0, 2fr) minmax(0, 1fr) 140px;
    }
  }
</style>
