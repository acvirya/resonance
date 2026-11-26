<script lang="ts">
  import { CheckCheck, MoreHorizontal, X } from 'lucide-svelte';
  import type { Track } from '$lib/types/music';
  import type { TrackSelection } from '$lib/stores/track-selection.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { queue } from '$lib/playback/queue.svelte';
  import { downloads } from '$lib/downloads/downloads.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { trackBatch, type SelectionAction } from '$lib/services/track-batch';
  let {
    selection,
    tracks,
    playlistId,
    onselectall,
    selectLabel,
    showControls,
  }: {
    selection: TrackSelection;
    tracks: Track[];
    playlistId?: string;
    onselectall: () => void;
    selectLabel: string;
    showControls: boolean;
  } = $props();
  let selected = $derived(tracks.filter((track) => selection.ids.has(track.id)));
  let confirming = $state(false),
    saving = $state(false);
  async function apply(action: SelectionAction) {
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
  export function openActions(event: MouseEvent) {
    if (!selected.length || saving) return;
    contextMenu.open(event, [
      {
        label: 'Download selected',
        action: () => void downloads.startSelection(selected).catch((e) => toasts.show(e)),
        get disabled() {
          return !selected.some((track) => !library.snapshot(track).downloaded);
        },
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
        get disabled() {
          return !selected.some((track) => library.snapshot(track).downloaded);
        },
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

{#if showControls}
  <div class="flex h-11 min-w-0 items-center justify-between gap-2 text-xs">
    <span role="status" class="font-medium text-emerald-300">{selected.length} selected</span>
    <div class="flex items-center gap-1">
      <button
        class="button-secondary px-3 sm:px-4"
        aria-label={selectLabel}
        title={selectLabel}
        disabled={saving}
        onclick={onselectall}
        ><CheckCheck class="h-4 w-4" /><span class="hidden text-xs sm:inline">{selectLabel}</span
        ></button
      >
      <button
        class="icon-button"
        aria-label="Actions for selected tracks"
        disabled={!selected.length || saving}
        onclick={openActions}><MoreHorizontal class="h-5 w-5" /></button
      >
      <button
        class="icon-button"
        aria-label="Clear track selection"
        disabled={saving}
        onclick={() => selection.clear()}><X class="h-4 w-4" /></button
      >
    </div>
  </div>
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
      Selected tracks are also removed from Favorites, all playlists, downloads, and the cache.
      Playback history is preserved. One Undo restores the selection. Audio that exceeds the Undo
      storage limit must be downloaded again.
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
