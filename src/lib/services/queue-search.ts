import type { Track } from '$lib/types/music';
import { fuzzyMatch } from './storage';

export type QueueEntry = { track: Track; index: number };

/** Preserve original positions (including duplicates) and yield during large searches. */
export async function searchQueue(
  tracks: Track[],
  query: string,
  signal: AbortSignal,
): Promise<QueueEntry[]> {
  const results: QueueEntry[] = [];
  for (let start = 0; start < tracks.length; start += 500) {
    if (signal.aborted) return [];
    for (let index = start; index < Math.min(start + 500, tracks.length); index++) {
      const track = tracks[index];
      if (fuzzyMatch(query, `${track.title} ${track.artist ?? ''} ${track.album ?? ''}`))
        results.push({ track, index });
    }
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
  return signal.aborted ? [] : results;
}
