import type { Track } from '$lib/types/music';
import { library, type LibraryStore, type TrackBatchAction } from '$lib/stores/library.svelte';
import { undo } from '$lib/stores/undo.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
import { refreshCatalogue, refreshCatalogueTracks } from './catalogue';

export type SelectionAction = Exclude<TrackBatchAction, 'download' | 'playlist-add'>;

export async function trackBatch(
  tracks: Track[],
  action: SelectionAction,
  playlistId?: string,
  store: LibraryStore = library,
): Promise<void> {
  if (!tracks.length) return;
  if (action === 'playlist-remove') return playlists.changeTracks(tracks, action, playlistId);
  const saved = await store.batch(tracks, action);
  const refresh = action === 'delete-download'
    ? refreshCatalogueTracks(saved.tracks, { reconcileDownloads: false })
    : refreshCatalogue(saved.tracks, action === 'remove' ? tracks : undefined);
  await Promise.all([
    undo.refresh(),
    refresh.catch((error) =>
      toasts.show(`Catalogue saved, but its view could not be refreshed: ${String(error)}`),
    ),
  ]);
}

export async function removeTrack(
  track: Track,
  action: 'remove' | 'delete-download',
  store: LibraryStore = library,
): Promise<boolean> {
  try {
    await trackBatch([track], action, undefined, store);
    return true;
  } catch (error) {
    toasts.show(error);
    return false;
  }
}
