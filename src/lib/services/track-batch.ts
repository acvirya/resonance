import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import { undo } from '$lib/stores/undo.svelte';
import { refreshCatalogue } from './catalogue';
export type TrackBatchAction =
  'add' | 'remove' | 'delete-download' | 'playlist-add' | 'playlist-remove';
export async function trackBatch(
  tracks: Track[],
  action: TrackBatchAction,
  playlistId?: string,
  newPlaylistName?: string,
): Promise<void> {
  if (!tracks.length) return;
  await invoke('track_batch', { tracks, action, playlistId, newPlaylistName });
  await undo.refresh();
  await refreshCatalogue();
}
