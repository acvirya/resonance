import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';

export async function eligibleLocalCandidateIds(tracks: readonly Track[]): Promise<Set<string>> {
  const ids = tracks.flatMap((track) => track.youtubeId ?? []);
  return new Set(await invoke<string[]>('recommendation_filter_candidates', { ids }));
}
