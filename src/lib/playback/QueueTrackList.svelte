<script lang="ts">
  import { Check, MoreHorizontal } from 'lucide-svelte';
  import { onDestroy, onMount, tick } from 'svelte';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import TrackAvailability from '$lib/components/TrackAvailability.svelte';
  import TrackSelectionBar from '$lib/components/TrackSelectionBar.svelte';
  import VirtualList from '$lib/components/VirtualList.svelte';
  import { getUiPlatform } from '$lib/platform';
  import { cataloguePageSize } from '$lib/services/catalogue-query';
  import { trackMenu } from '$lib/services/track-actions';
  import { isPlayable } from '$lib/services/tracks';
  import { library } from '$lib/stores/library.svelte';
  import { preferences } from '$lib/stores/preferences.svelte';
  import { TrackSelection } from '$lib/stores/track-selection.svelte';
  import type { Track } from '$lib/types/music';
  import { player } from './player.svelte';
  import { queue } from './queue.svelte';

  let {
    tracks, playing = false, filtered = false, stickyHeader, bottomInset = 0,
  }: {
    tracks: Track[];
    playing?: boolean;
    filtered?: boolean;
    stickyHeader?: HTMLElement;
    bottomInset?: number;
  } = $props();
  const desktop = getUiPlatform() === 'desktop';
  const selection = new TrackSelection();
  const key = (track: Track) => playing ? track.queueEntryId! : track.id;
  const order = $derived(tracks.map(key));
  const selectedCount = $derived(selection.count(order.length));
  const pendingHydration = new Set<string>();
  let root: HTMLDivElement;
  let selectionBar = $state<TrackSelectionBar>();
  let pointerType = 'mouse';
  let pointerFocus = $state<string>();
  let suppressClick = false;
  let moveFrom = $state(-1);
  let dropAt = $state(-1);
  let initialIndex = $state(-1);
  let press: {
    id: number; x: number; y: number; index: number; last: number; mouse: boolean;
    track: Track; timer?: ReturnType<typeof setTimeout>; mode?: 'select' | 'move';
  } | undefined;

  $effect(() => {
    selection.retain(order);
    if (press && order[press.index] !== key(press.track)) finishPress();
  });
  onMount(() => {
    if (playing && !filtered && queue.currentTrack)
      initialIndex = order.indexOf(queue.currentTrack.queueEntryId!);
  });
  onDestroy(finishPress);

  async function hydrateRows(rows: Track[]) {
    const pending: Track[] = [];
    for (const track of rows) {
      // Queue snapshots omit local paths and catalogue membership.
      if (
        !isPlayable(track) ||
        pendingHydration.has(track.id) ||
        library.snapshot(track).inLibrary !== undefined
      )
        continue;
      pendingHydration.add(track.id);
      pending.push(track);
    }
    try {
      for (let offset = 0; offset < pending.length; offset += cataloguePageSize)
        await library.hydrate(pending.slice(offset, offset + cataloguePageSize));
    } catch {
      // Preserve the saved display data and retry when the row range changes.
    } finally {
      for (const track of pending) pendingHydration.delete(track.id);
    }
  }

  function startPress(event: PointerEvent, index: number, track: Track) {
    if (!event.isPrimary || event.button !== 0) return;
    finishPress();
    suppressClick = false;
    pointerType = event.pointerType || 'mouse';
    const mouse = desktop && pointerType === 'mouse';
    pointerFocus = mouse ? key(track) : undefined;
    press = { id: event.pointerId, x: event.clientX, y: event.clientY, index, last: index, track, mouse };
    if (!mouse) press.timer = setTimeout(() => addRange(index), 500);
  }

  function addRange(index: number) {
    if (!press) return;
    clearTimeout(press.timer);
    press.mode = 'select';
    selection.includeRange(order, press.last, index);
    press.last = index;
    suppressClick = true;
  }

  function pointerMove(event: PointerEvent) {
    if (!press || event.pointerId !== press.id) return;
    const dx = Math.abs(event.clientX - press.x);
    const dy = Math.abs(event.clientY - press.y);
    if (!press.mode && Math.hypot(dx, dy) > (press.mouse ? 5 : 12)) {
      const reorder = playing && !filtered && (press.mouse || (dx > dy && !selection.active));
      if (reorder) {
        clearTimeout(press.timer);
        press.mode = 'move';
        moveFrom = press.index;
        suppressClick = true;
      } else if (!press.mouse && selection.active) addRange(press.index);
      else finishPress(event);
    }
    if (!press?.mode) return;
    const row = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>('[data-virtual-index]');
    if (!row || !root.contains(row)) return;
    const index = Number(row.dataset.virtualIndex);
    if (press.mode === 'select') {
      if (index !== press.last) addRange(index);
    } else {
      const bounds = row.getBoundingClientRect();
      dropAt = event.clientY < bounds.top + bounds.height / 2 ? index : index + 1;
    }
  }

  function finishPress(event?: PointerEvent) {
    if (!press || (event && event.pointerId !== press.id)) return;
    clearTimeout(press.timer);
    if (event?.type === 'pointerup' && press.mode === 'move' && dropAt >= 0 && !filtered &&
        queue.queue[moveFrom]?.queueEntryId === press.track.queueEntryId)
      queue.moveTrack(moveFrom, dropAt);
    press = undefined;
    moveFrom = dropAt = -1;
  }

  function preserveTouchDrag(node: HTMLElement) {
    function touchMove(event: TouchEvent) {
      if (press && (press.mode || selection.active) && event.touches.length === 1 && event.cancelable)
        event.preventDefault();
    }
    node.addEventListener('touchmove', touchMove, { passive: false });
    return { destroy: () => node.removeEventListener('touchmove', touchMove) };
  }

  async function play(track: Track, row: HTMLElement) {
    if (player.isLoading || queue.isNavigating) return;
    if (playing) {
      if (track.queueEntryId === queue.currentTrack?.queueEntryId) void queue.togglePlay();
      else void queue.playTrack(track);
    } else {
      const restoreFocus = document.activeElement === row;
      const scroller = root?.closest('[data-queue-scroll]');
      void queue.playRadioTrack(track);
      await tick();
      if (restoreFocus && !row.isConnected && document.activeElement === document.body) {
        const target = root?.querySelector<HTMLElement>('[data-row-focus]')
          ?? scroller?.querySelector<HTMLElement>('[data-up-next-jump]');
        target?.focus({ preventScroll: true });
      }
    }
  }

  function click(event: MouseEvent, track: Track) {
    if (suppressClick && event.detail) {
      suppressClick = false;
      return;
    }
    const additive = event.ctrlKey || event.metaKey;
    const mouse = desktop && event.detail > 0 && pointerType === 'mouse';
    if (mouse && !additive && !event.shiftKey) selection.selectOnly(key(track));
    else if (additive || event.shiftKey || (selection.active && event.detail > 0))
      selection.select(key(track), order, event.shiftKey, additive);
    else void play(track, event.currentTarget as HTMLElement);
  }

  function openMenu(event: MouseEvent, track: Track, viaButton = false) {
    if (!viaButton && (press && !press.mouse || (event instanceof PointerEvent && event.pointerType === 'touch'))) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    finishPress();
    if (desktop && !selection.has(key(track))) selection.selectOnly(key(track));
    if ((desktop ? selectedCount > 1 : selection.active) && selectedCount) {
      selectionBar?.openActions(event);
      return;
    }
    trackMenu(event, track, {
      onSelect: desktop ? undefined : () => selection.include(key(track), order),
      onRemoveFromQueue: playing ? () => queue.removeFromQueue(key(track)) : undefined,
    });
  }

  function selectionKeys(event: KeyboardEvent) {
    if (event.key === 'Escape' && selection.active) {
      event.stopPropagation();
      finishPress();
      selection.clear();
    } else if ((desktop || selection.active) && (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'a' && order.length) {
      event.preventDefault();
      selection.all(order);
    }
  }

  function rowKeys(event: KeyboardEvent, track: Track) {
    if (!desktop) return;
    if (!['Control', 'Meta', 'Shift'].includes(event.key)) pointerFocus = undefined;
    if (event.key === ' ') {
      event.preventDefault();
      selection.select(key(track), order, event.shiftKey, event.ctrlKey || event.metaKey);
    }
    if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
      event.preventDefault();
      const row = event.currentTarget as HTMLElement;
      const bounds = row.getBoundingClientRect();
      row.dispatchEvent(new MouseEvent('contextmenu', {
        bubbles: true, cancelable: true, clientX: bounds.left, clientY: bounds.bottom,
      }));
    }
  }

  function duration(seconds: number) {
    const total = Number.isFinite(seconds) && seconds > 0 ? Math.floor(seconds) : 0;
    return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, '0')}`;
  }
</script>

<svelte:window onpointermove={pointerMove} onpointerup={finishPress} onpointercancel={finishPress} onblur={() => finishPress()} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div bind:this={root} use:preserveTouchDrag class="min-w-0 px-2" onkeydown={selectionKeys}>
  {#if selection.active}
    <TrackSelectionBar
      bind:this={selectionBar}
      {selection}
      {selectedCount}
      {tracks}
      identify={key}
      onselectall={() => selection.all(order)}
      showControls={!desktop}
      onRemoveFromQueue={playing ? (items) => queue.removeQueueEntries(items.map(key)) : undefined}
    />
  {/if}
  <VirtualList
    items={tracks}
    getKey={key}
    rowHeight={54}
    label={playing ? 'Playing queue' : 'Up Next'}
    scrollContainer="[data-queue-scroll]"
    scrollToIndex={initialIndex}
    onRenderRange={playing ? hydrateRows : undefined}
    {stickyHeader}
    {bottomInset}
  >
    {#snippet children(item, index)}
      {@const snapshot = library.snapshot(item)}
      {@const track = snapshot.coverUrl || !item.coverUrl ? snapshot : { ...snapshot, coverUrl: item.coverUrl }}
      {@const name = preferences.displayTitle(track)}
      {@const current = playing && key(item) === queue.currentTrack?.queueEntryId}
      {@const selected = selection.has(key(item))}
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        oncontextmenu={(event) => openMenu(event, item)}
        class="relative isolate flex h-full min-w-0 select-none items-center gap-2 px-2.5 text-xs {selected
          ? 'bg-emerald-400/15'
          : current ? 'bg-emerald-400/8' : 'hover:bg-zinc-900'}"
        class:opacity-40={moveFrom === index}
      >
        <button
          type="button"
          data-row-focus
          data-queue-index={playing ? index : undefined}
          data-current={playing ? current : undefined}
          class="track-row-focus absolute inset-0 z-0 {playing && !filtered ? 'cursor-grab active:cursor-grabbing' : 'cursor-pointer'}"
          class:pointer-focus={pointerFocus === key(item)}
          aria-label={playing ? `Play ${name}` : `Play ${name} from Up Next`}
          aria-pressed={desktop || selection.active ? selected : undefined}
          aria-current={current ? 'true' : undefined}
          onpointerdown={(event) => startPress(event, index, item)}
          onclick={(event) => click(event, item)}
          ondblclick={(event) => {
            if (desktop && pointerType === 'mouse' && !suppressClick && !event.ctrlKey && !event.metaKey && !event.shiftKey)
              void play(item, event.currentTarget);
          }}
          onblur={() => { if (pointerFocus === key(item)) pointerFocus = undefined; }}
          onkeydown={(event) => rowKeys(event, item)}
        ></button>
        {#if dropAt >= 0 && dropAt !== moveFrom && dropAt !== moveFrom + 1}
          {#if dropAt === index || (dropAt === order.length && index === order.length - 1)}
            <div class="pointer-events-none absolute inset-x-2 z-10 h-0.5 rounded bg-emerald-400 {dropAt === index ? 'top-0' : 'bottom-0'}"></div>
          {/if}
        {/if}
        {#if !desktop && selection.active}
          <span class="pointer-events-none relative z-10 flex size-4 shrink-0 items-center" aria-hidden="true">
            {#if selected}<Check class="size-4 text-emerald-400" />{:else}<span class="size-3.5 rounded border border-zinc-600"></span>{/if}
          </span>
        {/if}
        <div class="pointer-events-none relative z-10 shrink-0">
          <TrackCover
            {track}
            size="sm"
            thumbnailWithoutSource={playing && track.inLibrary !== undefined}
          />
        </div>
        <div class="pointer-events-none relative z-10 min-w-0 flex-1">
          <p class="flex min-w-0 items-start gap-1 font-semibold {current ? 'text-emerald-300' : 'text-zinc-200'}">
            <span class="truncate">{name}</span><TrackAvailability {track} />
          </p>
          <p class="truncate text-[11px] text-zinc-400">{track.artist?.trim() || 'Unknown Artist'}</p>
        </div>
        <span class="pointer-events-none relative z-10 font-mono text-[11px] text-zinc-500 tabular-nums">{duration(track.duration)}</span>
        {#if !desktop}
          <button type="button" class="icon-button relative z-10 shrink-0" aria-label={`Actions for ${name}`}
            aria-haspopup="menu" onclick={(event) => openMenu(event, item, true)}><MoreHorizontal class="size-5" /></button>
        {/if}
      </div>
    {/snippet}
  </VirtualList>
</div>
