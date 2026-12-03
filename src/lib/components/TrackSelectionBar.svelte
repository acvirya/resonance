<script lang="ts">
  import { CheckCheck, MoreHorizontal, X } from 'lucide-svelte';
  import type { Track } from '$lib/types/music';
  import type { TrackSelection } from '$lib/stores/track-selection.svelte';
  import { contextMenu, type ContextMenuItem } from '$lib/stores/contextMenu.svelte';
  import { queue } from '$lib/playback/queue.svelte';
  import { downloads } from '$lib/downloads/downloads.svelte';
  import { toasts } from '$lib/stores/toasts.svelte';
  import { library } from '$lib/stores/library.svelte';
  import { trackBatch, type SelectionAction } from '$lib/services/track-batch';
  let {
    selection,
    selectedCount,
    tracks,
    resolveAll,
    playlistId,
    onselectall,
    showControls,
    identify = (track: Track) => track.id,
    onRemoveFromQueue,
  }: {
    selection: TrackSelection;
    selectedCount: number;
    tracks: Track[];
    resolveAll?: (signal: AbortSignal) => Promise<Track[] | undefined>;
    playlistId?: string;
    onselectall: () => void;
    showControls: boolean;
    identify?: (track: Track) => string;
    onRemoveFromQueue?: (tracks: Track[]) => void;
  } = $props();
  let confirming = $state.raw<Track[]>();
  let saving = $state(false);
  async function apply(action: SelectionAction, selected: Track[]) {
    saving = true;
    try {
      await trackBatch(selected, action, playlistId);
      selection.clear();
      confirming = undefined;
    } catch (error) {
      toasts.show(error);
    } finally {
      saving = false;
    }
  }
  export function openActions(event: MouseEvent) {
    if (!selectedCount || saving) return;
    const resolve = resolveAll;
    if (resolve) {
      void contextMenu.openDeferred(event, async (signal) => {
        const selected = await resolve(signal);
        return selected?.length ? actions(selected) : undefined;
      });
    } else {
      contextMenu.open(event, actions(tracks.filter((track) => selection.has(identify(track)))));
    }
  }
  function actions(selected: Track[]): ContextMenuItem[] {
    return [
      ...(onRemoveFromQueue ? [{
        label: 'Remove selected from Queue',
        danger: true,
        action: () => onRemoveFromQueue?.(selected),
      }] : []),
      {
        label: 'Download selected',
        action: () => void downloads.startSelection(selected).catch((e) => toasts.show(e)),
        get disabled() {
          return !selected.some((track) => !library.snapshot(track).downloaded);
        },
      },
      { label: 'Add selected to Collections', action: () => void apply('add', selected) },
      { label: 'Add selected to playlist', playlistTracks: selected, action: () => {} },
      ...(!onRemoveFromQueue ? [
        { label: 'Queue selected next', action: () => queue.queueMany(selected, 'next') },
        { label: 'Queue selected last', action: () => queue.queueMany(selected, 'last') },
      ] : []),
      ...(playlistId
        ? [
            {
              label: 'Remove selected from playlist',
              danger: true,
              action: () => void apply('playlist-remove', selected),
            },
          ]
        : []),
      {
        label: 'Delete selected downloads',
        danger: true,
        get disabled() {
          return !selected.some((track) => library.snapshot(track).downloaded);
        },
        action: () => void apply('delete-download', selected),
      },
      {
        label: 'Remove selected from Collections',
        danger: true,
        action: () => (confirming = selected),
      },
    ];
  }
</script>

{#if showControls}
  <div use:selection.region class="flex h-11 min-w-0 items-center justify-between gap-2 text-xs">
    <span role="status" class="font-medium text-emerald-300">{selectedCount} selected</span>
    <div class="flex items-center gap-1">
      <button class="button-secondary px-3 sm:px-4" disabled={saving} onclick={onselectall}
        ><CheckCheck class="h-4 w-4" /><span class="text-xs whitespace-nowrap">Select All</span
        ></button
      >
      <button
        class="icon-button"
        aria-label="Actions for selected tracks"
        disabled={!selectedCount || saving}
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
    use:selection.region
    class="my-2 space-y-3 rounded-xl border border-rose-900 bg-zinc-900 p-4"
    role="alertdialog"
    aria-modal="false"
    aria-label="Remove selected tracks"
  >
    <p class="text-sm font-medium">Remove {confirming.length} tracks from Collections?</p>
    <p class="text-xs leading-relaxed text-zinc-400">
      Selected tracks are also removed from Favorites, all playlists, downloads, and the cache.
      Their recommendation data is discarded.
      Playback history is preserved. One Undo restores the selection. Audio that exceeds the Undo
      storage limit must be downloaded again.
    </p>
    <div class="flex flex-wrap gap-2">
      <button class="button-secondary" disabled={saving} onclick={() => (confirming = undefined)}
        >Cancel</button
      >
      <button
        class="button-secondary text-rose-400"
        disabled={saving}
        onclick={() => confirming && void apply('remove', confirming)}
        >{saving ? 'Removing...' : 'Remove selected tracks'}</button
      >
    </div>
  </div>
{/if}
