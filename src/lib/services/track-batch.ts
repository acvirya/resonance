import type { Track } from '$lib/types/music';
import { library, type TrackBatchAction } from '$lib/stores/library.svelte';
import { undo } from '$lib/stores/undo.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
import { refreshCatalogue } from './catalogue';

export type SelectionAction = Exclude<TrackBatchAction, 'download' | 'playlist-add'>;

export async function trackBatch(
  tracks: Track[],
  action: SelectionAction,
  playlistId?: string,
): Promise<void> {
  if (!tracks.length) return;
  if (action === 'playlist-remove') return playlists.changeTracks(tracks, action, playlistId);
  const saved = await library.batch(tracks, action);
  await Promise.all([
    undo.refresh(),
    refreshCatalogue(saved.tracks).catch((error) =>
      toasts.show(`Catalogue saved, but its view could not be refreshed: ${String(error)}`),
    ),
  ]);
}
