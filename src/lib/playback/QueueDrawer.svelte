<script lang="ts">
  import { preferences } from '$lib/stores/preferences.svelte';
  import { X, Trash2, GripVertical, Volume2, Search, ListMusic } from 'lucide-svelte';
  import { queue } from './queue.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { youtubeLinkItems } from '$lib/services/track-actions';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import TrackAvailability from '$lib/components/TrackAvailability.svelte';
  import VirtualList from '$lib/components/VirtualList.svelte';
  import { onDestroy } from 'svelte';
  import Drawer from '$lib/components/Drawer.svelte';
  import { searchQueue, type QueueEntry } from './queue-search';
  import QueueRadio from './QueueRadio.svelte';
  import type { Track } from '$lib/types/music';

  let search = $state('');
  let matches = $state.raw<QueueEntry[]>([]);
  let filtering = $state(false);
  const entries = $derived(queue.queue.map((track, index) => ({ track, index })));
  const filtered = $derived(search.trim() ? matches : entries);
  $effect(() => {
    const tracks = queue.queue,
      query = search.trim();
    if (!query) {
      filtering = false;
      return;
    }
    const controller = new AbortController();
    filtering = true;
    const timer = setTimeout(() => {
      void searchQueue(tracks, query, controller.signal).then((result) => {
        if (controller.signal.aborted) return;
        matches = result;
        filtering = false;
      });
    }, 100);
    return () => {
      clearTimeout(timer);
      controller.abort();
    };
  });
  function close() {
    queue.isDrawerOpen = false;
  }
  let draggedIndex = $state<number | null>(null);
  let dropInsertIndex = $state<number | null>(null); // Slot penyisipan: 0 s/d queue.length
  let isDragging = $state(false);

  let startY = 0;

  function sameTrack(a: Track | null | undefined, b: Track | null | undefined): boolean {
    return !!a && !!b && !!a.queueEntryId && a.queueEntryId === b.queueEntryId;
  }

  const currentIndex = $derived(
    filtered.findIndex(({ track }) => sameTrack(track, queue.currentTrack)),
  );
  onDestroy(() => {
    window.removeEventListener('pointermove', handlePointerMove);
    window.removeEventListener('pointerup', handlePointerUp);
    window.removeEventListener('pointercancel', cancelDrag);
  });

  // 1. Pointer Down: Mulai pelacakan klik kiri
  function handlePointerDown(e: PointerEvent, index: number): void {
    if (e.button !== 0 || search.trim()) return;
    draggedIndex = index;
    dropInsertIndex = null;
    isDragging = false;
    startY = e.clientY;
    window.addEventListener('pointermove', handlePointerMove);
    window.addEventListener('pointerup', handlePointerUp);
    window.addEventListener('pointercancel', cancelDrag);
  }

  // 2. Pointer Move: Deteksi pergeseran mouse
  function handlePointerMove(e: PointerEvent): void {
    if (draggedIndex === null) return;
    if (!isDragging) {
      if (Math.abs(e.clientY - startY) > 4) {
        isDragging = true;
      } else {
        return;
      }
    }

    const element = document.elementFromPoint(e.clientX, e.clientY);
    const row = element?.closest<HTMLElement>('[data-queue-index]');
    if (!row) return;
    const targetIndex = Number(row.dataset.queueIndex);
    if (!Number.isFinite(targetIndex)) return;
    const rect = row.getBoundingClientRect();
    const midY = rect.top + rect.height / 2;
    // Hitung slot target penyisipan (0 s/d queue.length)
    dropInsertIndex = e.clientY < midY ? targetIndex : targetIndex + 1;
  }

  // 3. Pointer Up: Selesaikan pergeseran / Drop
  function handlePointerUp(): void {
    window.removeEventListener('pointermove', handlePointerMove);
    window.removeEventListener('pointerup', handlePointerUp);
    window.removeEventListener('pointercancel', cancelDrag);
    if (isDragging && draggedIndex !== null && dropInsertIndex !== null) {
      queue.moveTrack(draggedIndex, dropInsertIndex);
    }
    resetDragState();
    setTimeout(() => {
      isDragging = false;
    }, 60);
  }
  function cancelDrag(): void {
    window.removeEventListener('pointermove', handlePointerMove);
    window.removeEventListener('pointerup', handlePointerUp);
    window.removeEventListener('pointercancel', cancelDrag);
    resetDragState();
    isDragging = false;
  }
  $effect(() => {
    void search;
    void queue.queue;
    cancelDrag();
  });
  function resetDragState(): void {
    draggedIndex = null;
    dropInsertIndex = null;
  }

  function handleRowClick(track: Track): void {
    if (isDragging) return;
    void queue.playTrack(track);
  }

  function handleContextMenu(event: MouseEvent, track: Track): void {
    const entryId = track.queueEntryId;
    contextMenu.open(event, [
      {
        label: 'Remove from Queue',
        icon: Trash2,
        danger: true,
        action: () => {
          if (entryId) queue.removeFromQueue(entryId);
        },
      },
      ...youtubeLinkItems(track),
    ]);
  }

  function formatTime(seconds: number): string {
    if (!Number.isFinite(seconds) || seconds < 0) return '0:00';
    const total = Math.floor(seconds);
    const m = Math.floor(total / 60);
    const s = total % 60;
    return `${m}:${s.toString().padStart(2, '0')}`;
  }
</script>

<Drawer label="Playing tracks" onclose={close} fallbackFocus="[data-player-opener]">
  <div class="flex shrink-0 items-center justify-between px-5 pt-3 pb-2 md:pt-5">
    <div class="flex items-center gap-2.5">
      <ListMusic class="h-5 w-5 text-emerald-400" />
      <h3 class="text-base font-semibold text-white">Playing Tracks</h3>
      <span class="rounded-full bg-zinc-800 px-2 py-0.5 text-xs text-zinc-400"
        >{queue.queue.length}</span
      >
    </div>
    <button
      onclick={() => queue.clearQueue()}
      disabled={queue.queue.length === 0}
      title="Clear Queue"
      aria-label="Clear Queue"
      class="icon-button hover:text-rose-400"><Trash2 class="h-4.5 w-4.5" /></button
    >
  </div>
  <div class="shrink-0 border-b border-zinc-800/70 px-5 pt-1 pb-4">
    <div class="relative">
      <Search class="pointer-events-none absolute top-3.5 left-3 h-4 w-4 text-zinc-500" />
      <input
        data-drawer-focus
        type="search"
        bind:value={search}
        aria-label="Search queue"
        placeholder="Search the queue…"
        class="field pl-10"
      />
    </div>
    {#if search.trim()}<p role="status" class="mt-2 text-xs text-zinc-500">
        {filtering ? 'Searching…' : `${filtered.length} of ${queue.queue.length} tracks`}
      </p>{/if}
  </div>

  <!-- Scrollable Queue Body -->
  <div
    inert={filtering}
    aria-busy={filtering}
    class="min-h-0 shrink overflow-hidden px-3 pt-3 pb-3"
    style:flex-basis={`${filtered.length ? filtered.length * 56 + 24 : 108}px`}
  >
    {#if queue.queue.length === 0}
      <div
        class="rounded-xl border border-dashed border-zinc-800 p-8 text-center text-xs text-zinc-500"
      >
        The queue is empty. Play a track or choose Queue Next or Queue Last from its menu.
      </div>
    {:else if filtered.length === 0}
      <p class="px-4 py-10 text-center text-sm text-zinc-500">No matching tracks.</p>
    {:else}
      <VirtualList
        items={filtered}
        rowHeight={56}
        getKey={({ track }) => track.queueEntryId!}
        resetKey={search}
        label="Playing queue"
        maxHeight="100%"
        scrollToIndex={currentIndex}
      >
        {#snippet children(entry)}
          {@const { track, index: i } = entry}
          {@const isCurrent = sameTrack(track, queue.currentTrack)}
          <div
            data-queue-index={i}
            data-current={isCurrent}
            onpointerdown={(e) => {
              if (!(e.target as HTMLElement).closest('button')) handlePointerDown(e, i);
            }}
            onclick={() => handleRowClick(track)}
            onkeydown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                void queue.playTrack(track);
              }
            }}
            oncontextmenu={(e) => handleContextMenu(e, track)}
            role="button"
            tabindex="0"
            aria-label={`Play ${preferences.displayTitle(track)}`}
            class={`group relative flex h-[52px] ${search.trim() ? 'cursor-pointer' : 'cursor-grab'} items-center gap-3 rounded-xl border px-2.5 transition-all select-none focus-visible:outline-2 focus-visible:outline-emerald-400 active:cursor-grabbing ${
              isCurrent
                ? 'border-emerald-500/30 bg-emerald-500/15 shadow-sm'
                : 'border-transparent hover:bg-zinc-900/60'
            } ${draggedIndex === i && isDragging ? 'bg-zinc-900 opacity-25' : ''}`}
          >
            <!-- Indikator Atas: Selalu 2px crisp dengan GPU pixel-snapping -->
            {#if isDragging && dropInsertIndex === i && draggedIndex !== i && draggedIndex !== i - 1}
              <div
                class="pointer-events-none absolute -top-[3px] right-2 left-2 z-30 h-[2px] [transform:translateZ(0)] rounded-xs bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.9)]"
              ></div>
            {/if}

            <!-- Grip Icon / Playing Indicator -->
            <div class="pointer-events-none flex shrink-0 items-center justify-center">
              {#if isCurrent}
                <Volume2 class="h-4 w-4 animate-pulse text-emerald-400" />
              {:else}
                <GripVertical
                  class="h-4 w-4 text-zinc-600 transition-colors group-hover:text-zinc-400"
                />
              {/if}
            </div>

            <!-- Cover Album -->
            <div class="pointer-events-none shrink-0">
              <TrackCover {track} size="sm" />
            </div>

            <!-- Info Lagu -->
            <div class="pointer-events-none min-w-0 flex-1">
              <p
                class={`flex min-w-0 items-start gap-1 text-xs font-semibold ${isCurrent ? 'text-emerald-400' : 'text-zinc-200'}`}
              >
                <span class="min-w-0 truncate">{preferences.displayTitle(track)}</span>
                <TrackAvailability {track} />
              </p>
              <p class="truncate text-[11px] text-zinc-400">
                {track.artist?.trim() || 'Unknown Artist'}
              </p>
            </div>

            <!-- Durasi -->
            <span class="pointer-events-none font-mono text-[11px] text-zinc-500 tabular-nums">
              {formatTime(track.duration)}
            </span>

            <button
              class="icon-button"
              aria-label={`Remove ${preferences.displayTitle(track)} from queue`}
              title="Remove from queue"
              onpointerdown={(e) => e.stopPropagation()}
              onkeydown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') e.stopPropagation();
              }}
              onclick={(e) => {
                e.stopPropagation();
                queue.removeFromQueue(track.queueEntryId!);
              }}><X class="h-4 w-4" /></button
            >
            <!-- Indikator Bawah: Khusus lagu terakhir -->
            {#if isDragging && i === queue.queue.length - 1 && dropInsertIndex === queue.queue.length && draggedIndex !== i}
              <div
                class="pointer-events-none absolute right-2 -bottom-[3px] left-2 z-30 h-[2px] [transform:translateZ(0)] rounded-xs bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.9)]"
              ></div>
            {/if}
          </div>
        {/snippet}
      </VirtualList>
    {/if}
  </div>
  {#if queue.queue.length}<QueueRadio />{/if}
</Drawer>
