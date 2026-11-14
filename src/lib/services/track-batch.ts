import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import { undo } from '$lib/stores/undo.svelte';
import { refreshCatalogue } from './catalogue';
import { downloads } from '$lib/stores/downloads.svelte';
export type TrackBatchAction =
  'add' | 'remove' | 'delete-download' | 'playlist-add' | 'playlist-remove';
export async function trackBatch(
  tracks: Track[],
  action: TrackBatchAction,
  playlistId?: string,
  newPlaylistName?: string,
): Promise<void> {
  if (!tracks.length) return;
  const mutation = () =>
    invoke<string>('track_batch', { tracks, action, playlistId, newPlaylistName });
  if (action === 'remove' || action === 'delete-download')
    await downloads.withCancelledSources(tracks, mutation);
  else await mutation();
  await undo.refresh();
  await refreshCatalogue();
}
