<script lang="ts">
  import { CheckCheck, MoreHorizontal, X } from 'lucide-svelte';
  import type { Track } from '$lib/types/music';
  import type { TrackSelection } from '$lib/stores/track-selection.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { queue } from '$lib/stores/queue.svelte';
  import { downloads } from '$lib/stores/downloads.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { trackBatch, type TrackBatchAction } from '$lib/services/track-batch';
  let {
    selection,
    tracks,
    playlistId,
  }: { selection: TrackSelection; tracks: Track[]; playlistId?: string } = $props();
  let selected = $derived(tracks.filter((track) => selection.ids.has(track.id)));
  let confirming = $state(false),
    saving = $state(false);
  async function apply(action: TrackBatchAction) {
    saving = true;
    try {
      await trackBatch(selected, action, playlistId);
      selection.clear();
      confirming = false;
    } catch (error) {
      toasts.show(error);
    } finally {
      saving = false;
    }
  }
  function actions(event: MouseEvent) {
    contextMenu.open(event, [
      {
        label: 'Download selected',
        action: () => void downloads.startSelection(selected).catch((e) => toasts.show(e)),
        disabled: !selected.some((t) => !t.downloaded),
      },
      { label: 'Add selected to Collections', action: () => void apply('add') },
      { label: 'Add selected to playlist', playlistTracks: selected, action: () => {} },
      { label: 'Queue selected next', action: () => queue.queueMany(selected, 'next') },
      { label: 'Queue selected last', action: () => queue.queueMany(selected, 'last') },
      ...(playlistId
        ? [
            {
              label: 'Remove selected from playlist',
              danger: true,
              action: () => void apply('playlist-remove'),
            },
          ]
        : []),
      {
        label: 'Delete selected downloads',
        danger: true,
        disabled: !selected.some((t) => t.downloaded),
        action: () => void apply('delete-download'),
      },
      {
        label: 'Remove selected from Collections',
        danger: true,
        action: () => (confirming = true),
      },
    ]);
  }
</script>

<div class="flex min-w-0 flex-wrap items-center justify-between gap-2 py-2 text-xs">
  {#if selection.active}
    <span role="status" class="font-medium text-emerald-300">{selected.length} selected</span>
    <div class="flex items-center gap-1">
      <button
        class="button-secondary text-xs"
        disabled={saving}
        onclick={() => selection.all(tracks.map((t) => t.id))}
        ><CheckCheck class="mr-1 inline h-4 w-4" />Select this page</button
      >
      <button
        class="icon-button"
        aria-label="Actions for selected tracks"
        disabled={!selected.length || saving}
        onclick={actions}><MoreHorizontal class="h-5 w-5" /></button
      >
      <button
        class="icon-button"
        aria-label="Clear track selection"
        disabled={saving}
        onclick={() => selection.clear()}><X class="h-4 w-4" /></button
      >
    </div>
  {:else}
    <button class="button-secondary ml-auto text-xs" onclick={() => (selection.active = true)}
      >Select tracks</button
    >
  {/if}
</div>
{#if selection.active}
  <p class="pb-2 text-xs leading-relaxed text-zinc-500">
    Pilihan berlaku pada halaman ini. Download dan penambahan ke playlist juga menyimpan lagu ke
    Collections. Menghapus download mempertahankan Collections, Favorites dan playlist. Setiap aksi
    kelompok memiliki satu Undo di menu Resonance.
  </p>
{/if}
{#if confirming}
  <div
    class="my-2 space-y-3 rounded-xl border border-rose-900 bg-zinc-900 p-4"
    role="alertdialog"
    aria-modal="false"
    aria-label="Remove selected tracks"
  >
    <p class="text-sm font-medium">Remove {selected.length} tracks from Collections?</p>
    <p class="text-xs leading-relaxed text-zinc-400">
      Seluruh pilihan juga dihapus dari Favorites, semua playlist, download dan cache di perangkat.
      Riwayat pemutaran tetap tersimpan. Satu Undo memulihkan seluruh pilihan; audio yang melewati
      batas penampungan Undo perlu didownload ulang.
    </p>
    <div class="flex flex-wrap gap-2">
      <button class="button-secondary" disabled={saving} onclick={() => (confirming = false)}
        >Cancel</button
      >
      <button
        class="button-secondary text-rose-400"
        disabled={saving || !selected.length}
        onclick={() => void apply('remove')}
        >{saving ? 'Removing...' : 'Remove selected tracks'}</button
      >
    </div>
  </div>
{/if}
