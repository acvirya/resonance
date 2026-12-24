import type { Track } from '$lib/types/music';
import { localizedTrackTitles } from '$lib/services/track-titles';

export type QueueEntry = { track: Track; index: number };

function normalize(value: string): string {
  return value
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase();
}

function containsSubsequence(text: string, word: string[]): boolean {
  let index = 0;
  for (const char of text) {
    if (char !== word[index]) continue;
    index++;
    if (index === word.length) return true;
  }
  return false;
}

/** Preserve original positions (including duplicates) and yield during large searches. */
export async function searchQueue(
  tracks: Track[],
  query: string,
  signal: AbortSignal,
  getMetadata: (track: Track) => Track = (track) => track,
): Promise<QueueEntry[]> {
  const results: QueueEntry[] = [];
  const words = normalize(query)
    .split(/\s+/)
    .filter(Boolean)
    .map((word) => Array.from(word));
  for (let start = 0; start < tracks.length; start += 500) {
    if (signal.aborted) return [];
    for (let index = start; index < Math.min(start + 500, tracks.length); index++) {
      const track = tracks[index];
      const metadata = getMetadata(track);
      const titles = localizedTrackTitles(metadata)
        .map(({ name }) => name)
        .join(' ');
      const text = normalize(`${metadata.title} ${titles} ${metadata.artist ?? ''} ${metadata.album ?? ''}`);
      if (words.every((word) => containsSubsequence(text, word))) results.push({ track, index });
    }
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
  return signal.aborted ? [] : results;
}
