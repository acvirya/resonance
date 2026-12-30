<script lang="ts">
  import { preferences } from '$lib/stores/preferences.svelte';
  import { onDestroy, type Snippet } from 'svelte';
  import { SvelteMap } from 'svelte/reactivity';
  import type { RangeLoader } from '$lib/services/range-loader.svelte';
  import { trackRowHeight } from '$lib/stores/collection.svelte';
  import { TrackSelection } from '$lib/stores/track-selection.svelte';
  import TrackSelectionBar from './TrackSelectionBar.svelte';
  import { MoreHorizontal, Heart, Pause, Check, ArrowUp, ArrowDown } from 'lucide-svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { downloads } from '$lib/downloads/downloads.svelte';
  import { trackMenu } from '$lib/services/track-actions';

  import { isPlayable } from '$lib/services/tracks';
  import type { Track } from '$lib/types/music';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import TrackAvailability from '$lib/components/TrackAvailability.svelte';
  import VirtualList from '$lib/components/VirtualList.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { player } from '$lib/playback/player.svelte';
  import { queue } from '$lib/playback/queue.svelte';
  import type { SortField, SortOrder } from '$lib/services/catalogue-query';
  import { formatTime } from '$lib/format-duration';
  import { getUiPlatform } from '$lib/platform';

  let {
    tracks = [],
    source,
    onRemove,
    onDownload = (track: Track) => void downloads.start(track).catch((error) => toasts.show(error)),
    resetKey,
    playlistId,
    controls,
    sorting,
  }: {
    playlistId?: string;
    resetKey?: string | number;
    tracks?: Track[];
    source?: Pick<RangeLoader<Track>, 'total' | 'revision' | 'pending' | 'error' | 'get' | 'request' | 'retry' | 'read'>;
    onRemove?: (track: Track) => void;
    onDownload?: (track: Track) => void;
    controls?: Snippet;
    sorting?: { field: SortField; order: SortOrder; dateLabel: string; change: (column: SortField) => void };

  } = $props();

  const desktop = getUiPlatform() === 'desktop';
  const selection = new TrackSelection(resetSelection);
  const order = $derived(tracks.map((track) => track.id));
  const selectedRows = new SvelteMap<string, { track: Track; index: number }>();
  const selectedTracks = $derived(
    source
      ? [...selection.ids]
          .flatMap((id) => {
            const entry = selectedRows.get(id);
            return entry ? [entry] : [];
          })
          .sort((a, b) => a.index - b.index)
          .map(({ track }) => library.snapshot(track))
      : tracks,
  );
  const count = $derived(source ? (source.total ?? 0) : tracks.length);
  const selectedCount = $derived(selection.count(count));
  let anchor = -1;
  let selectionRequest = 0;
  let pendingRange: AbortController | undefined;
  let stickyHeader = $state<HTMLDivElement>();
  let selectionBar = $state<TrackSelectionBar>();
  let list = $state<HTMLDivElement>();
  let press:
    | {
        pointerId: number;
        touch: boolean;
        x: number;
        y: number;
        order: string[];
        lastIndex: number;
        selecting: boolean;
        timer: ReturnType<typeof setTimeout>;
      }
    | undefined;
  let suppressClick = false;
  let pointerType = 'mouse';
  $effect(() => {
    resetKey;
    selection.clear();
  });
  $effect(() => {
    if (!source) selection.retain(order);
  });
  onDestroy(() => selection.clear());
  function invalidateSelectionRead() {
    selectionRequest++;
    pendingRange?.abort();
    pendingRange = undefined;
  }
  function resetSelection() {
    cancelPress();
    invalidateSelectionRead();
    anchor = -1;
    selectedRows.clear();
  }
  function remember(track: Track, index: number) {
    selectedRows.set(track.id, { track, index });
  }
  function include(track: Track, index: number) {
    if (source) {
      invalidateSelectionRead();
      anchor = index;
      if (!selection.allResults) remember(track, index);
    }
    selection.include(track.id, source ? [track.id] : order);
  }
  function selectOnly(track: Track, index: number) {
    invalidateSelectionRead();
    if (source) {
      anchor = index;
      selectedRows.clear();
      remember(track, index);
    }
    selection.selectOnly(track.id);
  }
  async function selectRange(from: number, to: number, additive: boolean) {
    const start = Math.min(from, to);
    const end = Math.max(from, to) + 1;
    invalidateSelectionRead();
    selection.activate();
    const request = new AbortController();
    pendingRange = request;
    const results = source;
    const revision = results?.revision;
    const rows = await results?.read(start, end, request.signal);
    if (request.signal.aborted) return;
    pendingRange = undefined;
    if (results !== source) return;
    // A refreshed catalogue can map the same indices to different tracks.
    if (!rows || rows.length !== end - start || results?.revision !== revision) {
      toasts.show('Could not select the full range. Selection unchanged. Please try again.');
      return;
    }
    if (!additive) selectedRows.clear();
    selection.all(
      rows.map((track) => track.id),
      !additive,
    );
    if (!selection.allResults) rows.forEach((track, index) => remember(track, start + index));
  }
  function selectAll() {
    if (!count) return;
    invalidateSelectionRead();
    if (!source) return selection.all(order);
    selectedRows.clear();
    selection.selectAllResults();
  }
  async function readSelectedResults(signal: AbortSignal): Promise<Track[] | undefined> {
    const request = selectionRequest;
    const results = source;
    if (!results) return;
    // A catalogue refresh can race the read even when the filter and selection stay the same.
    for (let attempt = 0; attempt < 2; attempt++) {
      const revision = results.revision;
      const rows = await results.read(0, Infinity, signal);
      if (
        signal.aborted ||
        request !== selectionRequest ||
        !selection.allResults ||
        results !== source
      )
        return;
      if (revision !== results.revision) continue;
      if (rows && rows.length === results.total)
        return rows.filter((track) => selection.has(track.id));
      break;
    }
    throw new Error('Could not load all selected tracks. Please try again.');
  }
  function clickTrack(event: MouseEvent, track: Track, index: number) {
    if (suppressClick && event.detail > 0) {
      suppressClick = false;
      event.preventDefault();
      return;
    }
    const additive = event.ctrlKey || event.metaKey;
    const input = (event instanceof PointerEvent && event.pointerType) || pointerType;
    const desktopMouse = desktop && event.detail > 0 && input === 'mouse';
    if (desktopMouse && !additive && !event.shiftKey) {
      selectOnly(track, index);
      return;
    }
    if (desktop && event.detail === 0 && !additive && !event.shiftKey) handlePlay(track);
    else if (selection.active || additive || event.shiftKey) {
      selectTrack(track, index, event.shiftKey, additive);
      if (desktopMouse && !event.shiftKey && !selectedCount) selection.clear();
    } else handlePlay(track);
  }
  function doubleClickTrack(event: MouseEvent, track: Track) {
    if (desktop && pointerType === 'mouse' && !event.ctrlKey && !event.metaKey && !event.shiftKey)
      handlePlay(track);
  }
  function selectTrack(track: Track, index: number, range: boolean, additive: boolean) {
    if (!source) selection.select(track.id, order, range, additive);
    else if (range && anchor >= 0) void selectRange(anchor, index, additive);
    else {
      invalidateSelectionRead();
      anchor = index;
      selection.select(track.id, [track.id]);
      if (!selection.allResults) {
        if (selection.has(track.id)) remember(track, index);
        else selectedRows.delete(track.id);
      }
    }
  }
  function navigateSelection(from: number, to: number, extend: boolean) {
    if (!source) {
      if (extend) selection.extend(order, from, to);
      else selection.selectOnly(order[to]);
      return;
    }
    if (extend) {
      if (anchor < 0) anchor = from;
      void selectRange(anchor, to, false);
    } else {
      const track = source.get(to);
      if (track) selectOnly(track, to);
      else {
        anchor = to;
        void selectRange(to, to, false);
      }
    }
  }
  function rowKey(event: KeyboardEvent, track: Track, index: number) {
    if (!desktop) return;
    if (event.key === ' ') {
      event.preventDefault();
      selectTrack(track, index, event.shiftKey, event.ctrlKey || event.metaKey);
      if (!event.shiftKey && !selectedCount) selection.clear();
    }
    if (event.key !== 'ContextMenu' && !(event.shiftKey && event.key === 'F10')) return;
    event.preventDefault();
    const row = event.currentTarget as HTMLButtonElement;
    const bounds = row.getBoundingClientRect();
    row.dispatchEvent(
      new MouseEvent('contextmenu', {
        bubbles: true,
        cancelable: true,
        clientX: bounds.left,
        clientY: bounds.bottom,
      }),
    );
  }
  function cancelPress(event?: PointerEvent) {
    if (!press || (event && event.pointerId !== press.pointerId)) return;
    clearTimeout(press.timer);
    press = undefined;
  }
  function startSelection(index: number) {
    if (!press || press.order !== order) return;
    clearTimeout(press.timer);
    if (source) {
      const start = Math.min(press.lastIndex, index);
      const end = Math.max(press.lastIndex, index);
      for (let i = start; i <= end; i++) {
        const row = source.get(i);
        if (row) include(row, i);
      }
      anchor = index;
    } else selection.includeRange(order, press.lastIndex, index);
    press.lastIndex = index;
    press.selecting = true;
    suppressClick = true;
  }
  function startPress(event: PointerEvent, index: number) {
    if (!event.isPrimary || event.button !== 0) return;
    cancelPress();
    suppressClick = false;
    pointerType = event.pointerType || 'mouse';
    if (desktop && pointerType === 'mouse') return;
    press = {
      pointerId: event.pointerId,
      touch: event.pointerType === 'touch',
      x: event.clientX,
      y: event.clientY,
      order,
      lastIndex: index,
      selecting: false,
      timer: setTimeout(() => startSelection(index), 500),
    };
  }
  function move(event: PointerEvent) {
    if (!press || press.pointerId !== event.pointerId) return;
    if (press.order !== order || (!press.touch && !(event.buttons & 1))) {
      cancelPress();
      return;
    }
    if (!press.selecting) {
      if (Math.hypot(event.clientX - press.x, event.clientY - press.y) <= 10) return;
      if (press.touch && !selection.active) {
        cancelPress();
        return;
      }
      startSelection(press.lastIndex);
    }
    const row = document
      .elementFromPoint(event.clientX, event.clientY)
      ?.closest<HTMLElement>('[data-virtual-index]');
    if (!row || !list?.contains(row)) return;
    const index = Number(row.dataset.virtualIndex);
    if (index !== press.lastIndex) startSelection(index);
  }
  function preserveTouchDrag(node: HTMLElement) {
    // Let a normal swipe scroll, even when it starts on a track.
    function touchMove(event: TouchEvent) {
      if (press?.touch && selection.active && event.touches.length === 1 && event.cancelable)
        event.preventDefault();
    }
    node.addEventListener('touchmove', touchMove, { passive: false });
    return { destroy: () => node.removeEventListener('touchmove', touchMove) };
  }
  function selectionKey(event: KeyboardEvent) {
    if (event.target instanceof HTMLInputElement) return;
    if (event.key === 'Escape' && selection.active) {
      event.stopPropagation();
      selection.clear();
    }
    if (
      (desktop || selection.active) &&
      (event.ctrlKey || event.metaKey) &&
      event.key.toLowerCase() === 'a'
    ) {
      event.preventDefault();
      selectAll();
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


  function handleContextMenu(event: MouseEvent, track: Track, index: number): void {
    trackMenu(event, track, {
      onDownload,
      onRemove: onRemove ? () => onRemove?.(track) : undefined,
      onSelect: desktop ? undefined : () => include(track, index),
    });
  }
  function rightClick(event: MouseEvent, track: Track, index: number) {
    if (press?.touch || (event instanceof PointerEvent && event.pointerType === 'touch')) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    cancelPress();
    if (desktop) {
      if (!selection.has(track.id)) selectOnly(track, index);
      if (selectedCount > 1) selectionBar?.openActions(event);
      else handleContextMenu(event, track, index);
    } else if (selection.active) {
      if (!selectedCount) include(track, index);
      selectionBar?.openActions(event);
    } else handleContextMenu(event, track, index);
  }
</script>

{#snippet sortButton(column: SortField, label: string, alignment = '')}
  {#if sorting}
    {@const active = column === sorting.field}
    {@const direction = sorting.order === 'asc' ? 'ascending' : 'descending'}
    <button type="button"
      class="inline-flex min-h-8 min-w-0 items-center gap-1 text-left hover:text-white focus-visible:text-white {alignment}"
      class:text-emerald-300={active}
      aria-label={active ? `${label}, sorted by ${label} ${direction}` : `Sort by ${label}`}
      title={column === 'added' ? 'Sort by ' + label.toLowerCase() : undefined}
      onclick={() => sorting?.change(column)}>
      <span>{column === 'added' ? '#' : label}</span>
      {#if active}
        {#if sorting.order === 'asc'}<ArrowUp class="size-3 shrink-0" aria-hidden="true" />
        {:else}<ArrowDown class="size-3 shrink-0" aria-hidden="true" />{/if}
      {/if}
    </button>
  {/if}
{/snippet}

<svelte:window
  onpointermove={move}
  onpointerup={cancelPress}
  onpointercancel={cancelPress}
  onblur={() => cancelPress()}
/>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="w-full min-w-0 select-none" class:desktop onkeydown={selectionKey}>
  <div bind:this={stickyHeader} class="track-table-header sticky z-20 bg-zinc-950">
    {#if controls}<div class="pb-2">{@render controls()}</div>{/if}
    {#if source?.error}
      <div class="flex flex-wrap items-center gap-3 py-2" role="status">
        <p class="text-sm text-amber-300">{source.error}</p>
        <button class="button-secondary" onclick={() => source?.retry()}
          >Retry loading tracks</button
        >
      </div>
    {/if}
    {#if count}
      <div class="border-b border-zinc-800">
        {#if desktop || !selection.active}
          <div
            role="group"
            aria-label="Track columns"
            class="track-grid min-h-8 items-center px-2 text-[11px] font-semibold tracking-widest text-zinc-500 uppercase sm:px-3"
          >
            {#if sorting}
              <div class="col-span-full flex items-center lg:hidden">
                <select aria-label="Sort tracks by" class="min-h-9 bg-zinc-950 text-emerald-300"
                  value={sorting.field} onchange={event => sorting?.change(event.currentTarget.value as SortField)}>
                  <option value="added">{sorting.dateLabel}</option>
                  <option value="title">Title</option>
                  <option value="artist">Artist</option>
                  <option value="album">Album</option>
                  <option value="duration">Duration</option>
                </select>
                <button class="flex size-9 items-center justify-center text-emerald-300"
                  aria-label={sorting.order === 'asc' ? 'Ascending, switch to descending' : 'Descending, switch to ascending'}
                  onclick={() => sorting?.change(sorting.field)}>
                  {#if sorting.order === 'asc'}<ArrowUp class="size-4" />{:else}<ArrowDown class="size-4" />{/if}
                </button>
              </div>
              <div class="hidden lg:contents">
                {@render sortButton('added', sorting.dateLabel, 'justify-center')}
                <div class="flex items-center gap-4">
                  {@render sortButton('title', 'Title')}
                  {@render sortButton('artist', 'Artist')}
                </div>
                {@render sortButton('album', 'Album')}
                {@render sortButton('duration', 'Duration', desktop ? 'lg:justify-end lg:pr-14' : 'lg:justify-end')}
              </div>
            {:else}
            <span class="hidden text-center sm:block">#</span><span>Title</span><span
              class="hidden lg:block">Album</span
            >{#if desktop}<span class="hidden pr-14 text-right sm:block">Duration</span>{:else}<span
                class="text-right">Actions</span
              >{/if}
            {/if}
          </div>
        {/if}
        {#if selection.active}
          <TrackSelectionBar
            bind:this={selectionBar}
            {selection}
            {selectedCount}
            tracks={selectedTracks}
            resolveAll={selection.allResults ? readSelectedResults : undefined}
            {playlistId}
            onselectall={selectAll}
            showControls={!desktop}
          />
        {/if}
      </div>
    {/if}
  </div>
  {#if count}
    <div
      bind:this={list}
      use:selection.region
      use:preserveTouchDrag
      aria-busy={source?.pending || player.isLoading || queue.isNavigating}
    >
      <VirtualList
        {resetKey}
        items={tracks}
        {source}
        rowHeight={trackRowHeight}
        getKey={(track) => track.id}
        label="Track list"
        pageScroll
        {stickyHeader}
        onNavigate={desktop ? navigateSelection : undefined}
      >
        {#snippet children(row, index)}
          {@const track = library.snapshot(row)}
          {@const current = isCurrentTrack(track)}
          {@const playing = current && player.isPlaying && player.isLoaded(track)}
          {@const playable = isPlayable(track)}
          {@const favorite = library.isFavorite(track)}
          {@const selected = selection.has(track.id)}
          {@const name = preferences.displayTitle(track)?.trim() || 'Untitled track'}
          {@const playLabel = current
            ? playing
              ? `Pause ${name}`
              : `Resume ${name}`
            : `Play ${name}`}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            oncontextmenu={(event) => rightClick(event, track, index)}
            data-selected={selected}
            data-playing={current}
            class="track-row track-grid group relative isolate h-full items-center border-b border-zinc-900/50 px-2 text-sm sm:px-3"
          >
            <button
              role="row"
              data-row-focus
              type="button"
              onclick={(e) => clickTrack(e, track, index)}
              ondblclick={(e) => doubleClickTrack(e, track)}
              onpointerdown={(e) => startPress(e, index)}
              onkeydown={(e) => rowKey(e, track, index)}
              aria-selected={desktop || selection.active ? selected : undefined}
              aria-keyshortcuts={desktop ? 'Enter Space Shift+ArrowUp Shift+ArrowDown Shift+F10 Control+A Meta+A' : undefined}
              aria-label={playable ? playLabel : `Cannot play ${name}`}
              title={desktop ? `${playLabel} (double-click)` : playLabel}
              class="track-row-focus absolute inset-0 z-0"
            ></button>
            <div
              class="pointer-events-none relative z-10 hidden items-center justify-center font-mono text-xs text-zinc-500 sm:flex"
              aria-hidden="true"
            >
              {#if !desktop && selection.active}{#if selected}<Check
                    class="h-4 w-4 text-emerald-400"
                  />{:else}<span class="h-4 w-4 rounded border border-zinc-600"
                  ></span>{/if}{:else if playing}<Pause
                  class="h-4 w-4 text-emerald-400"
                />{:else}<span>{index + 1}</span>{/if}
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
                  <span class="track-row-title min-w-0 truncate">{name}</span>
                  <TrackAvailability {track} />
                </p>
                <p class="mt-1 truncate text-xs text-zinc-500">
                  {track.artist?.trim() || 'Unknown Artist'}{#if !playable}<span
                      class="text-amber-400"
                    >
                      · Source unavailable</span
                    >{/if}
                </p>
              </div>
            </div>
            <div
              class="pointer-events-none relative z-10 hidden min-w-0 truncate text-xs text-zinc-400 lg:block"
            >
              {track.album?.trim() || '—'}
            </div>
            <div class="pointer-events-none relative z-10 flex shrink-0 items-center justify-end">
              <span
                class="pointer-events-none mr-3 hidden w-10 text-right font-mono text-[11px] text-zinc-500 sm:block"
                >{formatTime(track.duration)}</span
              >
              <button
                type="button"
                onclick={() => library.toggleFavorite(track)}
                aria-label={favorite ? `Remove ${name} from favorites` : `Add ${name} to favorites`}
                aria-pressed={favorite}
                title="Favorite"
                class="icon-button pointer-events-auto"
                class:text-emerald-400={favorite}
                ><Heart class="h-4 w-4" fill={favorite ? 'currentColor' : 'none'} /></button
              >
              {#if !desktop}<button
                  type="button"
                  onclick={(e) => handleContextMenu(e, track, index)}
                  aria-label={`Actions for ${name}`}
                  aria-haspopup="menu"
                  title="Track actions"
                  class="icon-button pointer-events-auto"><MoreHorizontal class="h-5 w-5" /></button
                >{/if}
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
  .track-table-header::before {
    /* Cover the paint seam between separately positioned sticky surfaces. */
    position: absolute;
    inset: -1px 0 auto;
    height: 1px;
    background: inherit;
    pointer-events: none;
    content: '';
  }
  .track-grid {
    display: grid;
    grid-template-columns: minmax(0, 1fr) var(--track-action-width, 88px);
    gap: 8px;
  }
  .desktop {
    --track-action-width: 44px;
  }
  @media (min-width: 640px) {
    .desktop {
      --track-action-width: 96px;
    }
    .track-grid {
      grid-template-columns: 28px minmax(0, 1fr) var(--track-action-width, 140px);
      gap: 12px;
    }
  }
  @media (min-width: 1024px) {
    .track-grid {
      grid-template-columns: 28px minmax(0, 2fr) minmax(0, 1fr) var(--track-action-width, 140px);
    }
  }
</style>
