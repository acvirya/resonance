import type { Track } from '$lib/types/music';
import { library, type TrackBatchAction } from '$lib/stores/library.svelte';
import { undo } from '$lib/stores/undo.svelte';
import { refreshCatalogue } from './catalogue';

export type SelectionAction = Exclude<TrackBatchAction, 'download'>;

export async function trackBatch(
  tracks: Track[],
  action: SelectionAction,
  playlistId?: string,
  newPlaylistName?: string,
): Promise<void> {
  if (!tracks.length) return;
  const saved = await library.batch(tracks, action, playlistId, newPlaylistName);
  await Promise.all([undo.refresh(), refreshCatalogue(saved.tracks)]);
}
