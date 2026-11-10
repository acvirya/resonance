<script lang="ts">
  import { X, Trash2, GripVertical, Volume2 } from 'lucide-svelte';
  import { queue } from '$lib/stores/queue.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import TrackCover from '$lib/components/TrackCover.svelte';
  import type { Track } from '$lib/types/music';

  let draggedIndex = $state<number | null>(null);
  let dropInsertIndex = $state<number | null>(null); // Slot penyisipan: 0 s/d queue.length
  let isDragging = $state(false);

  let startY = 0;
  let scrollContainer = $state<HTMLElement | null>(null);

  function sameTrack(a: Track | null | undefined, b: Track | null | undefined): boolean {
    return !!a && !!b && a.id === b.id && a.source === b.source && a.filePath === b.filePath;
  }

  // Scroll otomatis secara INSTAN ke lagu aktif saat drawer dibuka atau track berganti
  $effect(() => {
    if (queue.isDrawerOpen && scrollContainer && queue.currentTrack) {
      const el = scrollContainer.querySelector<HTMLElement>('[data-current="true"]');
      el?.scrollIntoView({ block: 'center', behavior: 'instant' });
    }
  });

  // 1. Pointer Down: Mulai pelacakan klik kiri
  function handlePointerDown(e: PointerEvent, index: number): void {
    if (e.button !== 0) return;
    draggedIndex = index;
    dropInsertIndex = null;
    isDragging = false;
    startY = e.clientY;
    window.addEventListener('pointermove', handlePointerMove);
    window.addEventListener('pointerup', handlePointerUp);
    window.addEventListener('pointercancel', handlePointerUp);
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
    window.removeEventListener('pointercancel', handlePointerUp);
    if (isDragging && draggedIndex !== null && dropInsertIndex !== null) {
      queue.moveTrack(draggedIndex, dropInsertIndex);
    }
    resetDragState();
    setTimeout(() => {
      isDragging = false;
    }, 60);
  }
  function resetDragState(): void {
    draggedIndex = null;
    dropInsertIndex = null;
  }

  function handleRowClick(track: Track): void {
    if (isDragging) return;
    void queue.playTrack(track);
  }

  function handleContextMenu(event: MouseEvent, index: number): void {
    contextMenu.open(event, [
      {
        label: 'Remove from Queue',
        icon: Trash2,
        danger: true,
        action: () => queue.removeFromQueue(index),
      },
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

<aside
  class="flex h-full w-80 shrink-0 flex-col border-l border-zinc-800/80 bg-zinc-950/95 backdrop-blur-xl transition-all duration-300 select-none md:w-96"
>
  <!-- Header Drawer -->
  <div class="flex items-center justify-between border-b border-zinc-800/80 px-5 py-4">
    <div class="flex items-center gap-2">
      <h3 class="text-base font-bold tracking-wide text-white">Playing Tracks</h3>
      {#if queue.queue.length > 0}
        <span
          class="rounded-full bg-emerald-500/10 px-2 py-0.5 text-[11px] font-semibold text-emerald-400"
        >
          {queue.queue.length}
        </span>
      {/if}
    </div>
    <div class="flex items-center gap-1">
      {#if queue.queue.length > 0}
        <button
          onclick={() => queue.clearQueue()}
          title="Clear Queue"
          class="flex h-7 items-center gap-1 rounded-lg px-2 text-xs text-zinc-400 transition-colors hover:bg-zinc-800 hover:text-zinc-200"
        >
          <Trash2 class="h-3.5 w-3.5" />
          <span>Clear</span>
        </button>
      {/if}
      <button
        onclick={() => queue.toggleDrawer()}
        title="Close Queue"
        aria-label="Close Queue"
        class="flex h-7 w-7 items-center justify-center rounded-lg text-zinc-400 transition-colors hover:bg-zinc-800 hover:text-white"
      >
        <X class="h-4 w-4" />
      </button>
    </div>
  </div>

  <!-- Scrollable Queue Body -->
  <div bind:this={scrollContainer} class="flex-1 space-y-1 overflow-y-auto px-3 py-4">
    {#if queue.queue.length === 0}
      <div
        class="rounded-xl border border-dashed border-zinc-800 p-8 text-center text-xs text-zinc-500"
      >
        Antrean kosong. Putar lagu dari library atau klik kanan "Queue Next" / "Queue Last".
      </div>
    {:else}
      {#each queue.queue as track, i (track.id + '-' + i)}
        {@const isCurrent = sameTrack(track, queue.currentTrack)}
        <div
          data-queue-index={i}
          data-current={isCurrent}
          onpointerdown={(e) => handlePointerDown(e, i)}
          onclick={() => handleRowClick(track)}
          onkeydown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault();
              void queue.playTrack(track);
            }
          }}
          oncontextmenu={(e) => handleContextMenu(e, i)}
          role="button"
          tabindex="0"
          aria-label={`Play ${track.title}`}
          class={`group relative flex h-[52px] cursor-grab items-center gap-3 rounded-xl border px-2.5 transition-all select-none focus-visible:outline-2 focus-visible:outline-emerald-400 active:cursor-grabbing ${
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
              class={`truncate text-xs font-semibold ${isCurrent ? 'text-emerald-400' : 'text-zinc-200'}`}
            >
              {track.title}
            </p>
            <p class="truncate text-[11px] text-zinc-400">
              {track.artist ?? 'Unknown Artist'}
            </p>
          </div>

          <!-- Durasi -->
          <span class="pointer-events-none font-mono text-[11px] text-zinc-500 tabular-nums">
            {formatTime(track.duration)}
          </span>

          <!-- Indikator Bawah: Khusus lagu terakhir -->
          {#if isDragging && i === queue.queue.length - 1 && dropInsertIndex === queue.queue.length && draggedIndex !== i}
            <div
              class="pointer-events-none absolute right-2 -bottom-[3px] left-2 z-30 h-[2px] [transform:translateZ(0)] rounded-xs bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.9)]"
            ></div>
          {/if}
        </div>
      {/each}
    {/if}
  </div>
</aside>
