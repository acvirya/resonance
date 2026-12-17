import type { Track } from '$lib/types/music';
import { persistedTrack } from '$lib/services/persisted-track';

export const RADIO_VISIBLE_TRACKS = 10;
export const RADIO_RECENT_LIMIT = 1_024;
export const RADIO_PROMOTED_LIMIT = 128;
export const RADIO_CURSOR_LIMIT = 32;
export const RADIO_MAX_EMPTY_PAGES = 3;

interface RecommendationState {
  seed: string;
  suggestions: Track[];
  recent: string[];
  promoted: string[];
  lastPlayed: string | null;
}

export type RadioSnapshot = RecommendationState &
  (
    | { mode: 'offline'; batchOnline?: boolean }
    | {
        mode: 'radio';
        youtubeId: string;
        backlog: Track[];
        continuation: string | null;
        cursors: string[];
        exhausted: boolean;
        noProgress: number;
      }
  );

function videoId(value: unknown): string | null {
  return typeof value === 'string' && /^[\w-]{11}$/.test(value) ? value : null;
}

function cursor(value: unknown): string | null {
  // Keep the same token bounds as the native YouTube resolver.
  return typeof value === 'string' && /^[!-~]{1,4096}$/.test(value) ? value : null;
}

function strings(value: unknown, limit: number, parse: (item: unknown) => string | null) {
  return Array.isArray(value)
    ? [...new Set(value.slice(-limit).flatMap((item) => parse(item) ?? []))]
    : [];
}

export function sanitizeRadioSnapshot(input: unknown): RadioSnapshot | undefined {
  if (!input || typeof input !== 'object') return;
  const value = input as Record<string, unknown>;
  const seed = videoId(value.seed);
  if (!seed || (value.mode !== 'radio' && value.mode !== 'offline')) return;
  const seen = new Set<string>();
  function tracks(items: unknown, limit: number): Track[] {
    if (!Array.isArray(items)) return [];
    return items.slice(0, limit).flatMap((item) => {
      const track = persistedTrack(item);
      if (!track?.youtubeId || seen.has(track.youtubeId)) return [];
      seen.add(track.youtubeId);
      return [track];
    });
  }
  const state = {
    seed,
    suggestions: tracks(value.suggestions, value.mode === 'radio' ? RADIO_VISIBLE_TRACKS : 25),
    recent: strings(value.recent, RADIO_RECENT_LIMIT, videoId),
    promoted: strings(value.promoted, RADIO_PROMOTED_LIMIT, videoId),
    lastPlayed: videoId(value.lastPlayed),
  };
  if (value.mode === 'offline') return {
    ...state,
    mode: 'offline',
    batchOnline: typeof value.batchOnline === 'boolean' ? value.batchOnline : undefined,
  };
  return {
    ...state,
    mode: 'radio',
    youtubeId: videoId(value.youtubeId) ?? seed,
    // The native resolver accepts at most one page of 100 tracks per refill.
    backlog: tracks(value.backlog, 100),
    continuation: cursor(value.continuation),
    cursors: strings(value.cursors, RADIO_CURSOR_LIMIT, cursor),
    exhausted: value.exhausted === true,
    noProgress:
      typeof value.noProgress === 'number' && Number.isInteger(value.noProgress)
        ? Math.max(0, Math.min(RADIO_MAX_EMPTY_PAGES, value.noProgress))
        : 0,
  };
}
