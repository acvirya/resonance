import type { Track } from '$lib/types/music';

export type SortField = 'title' | 'artist' | 'album' | 'duration' | 'dateAdded';
export type SortOrder = 'asc' | 'desc';
export type SearchTrack = Pick<
  Track,
  'id' | 'title' | 'artist' | 'album' | 'duration' | 'dateAdded'
>;
export interface QueryRequest {
  id: number;
  tracks?: SearchTrack[];
  query: string;
  field: SortField;
  order: SortOrder;
}
export interface QueryResponse {
  id: number;
  indices: Uint32Array;
}

const collator = new Intl.Collator('id', { sensitivity: 'base', numeric: true });
const normalize = (text: string) =>
  text
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase();
function numeric(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}
function dateValue(value: unknown): number | null {
  if (value instanceof Date) return numeric(value.getTime());
  if (typeof value === 'number')
    return Number.isFinite(value) ? (Math.abs(value) < 1e11 ? value * 1000 : value) : null;
  if (typeof value !== 'string' || !value.trim()) return null;
  return /^-?\d+(?:\.\d+)?$/.test(value.trim())
    ? dateValue(Number(value))
    : numeric(Date.parse(value));
}
function compare(a: string | number | null, b: string | number | null, direction: number): number {
  if (a === null || a === '') return b === null || b === '' ? 0 : 1;
  if (b === null || b === '') return -1;
  return (
    (typeof a === 'number' && typeof b === 'number'
      ? a - b
      : collator.compare(String(a), String(b))) * direction
  );
}

/** Lives in a Worker: normalize metadata once and reuse sorted indices between keystrokes. */
export class TrackIndex {
  private rows;
  private sorted = new Map<string, number[]>();
  constructor(tracks: SearchTrack[]) {
    this.rows = tracks.map((track) => ({
      id: track.id,
      title: track.title.trim(),
      artist: track.artist?.trim() ?? '',
      album: track.album?.trim() ?? '',
      duration: numeric(track.duration),
      dateAdded: dateValue(track.dateAdded),
      text: normalize([track.title, track.artist, track.album].filter(Boolean).join(' ')),
    }));
  }
  query(query: string, field: SortField = 'title', order: SortOrder = 'asc'): Uint32Array {
    const key = `${field}:${order}`;
    let sorted = this.sorted.get(key);
    if (!sorted) {
      const direction = order === 'asc' ? 1 : -1;
      sorted = this.rows
        .map((_, i) => i)
        .sort((a, b) => {
          const left = this.rows[a],
            right = this.rows[b];
          return (
            compare(left[field], right[field], direction) ||
            compare(left.title, right.title, 1) ||
            collator.compare(left.id, right.id)
          );
        });
      this.sorted.set(key, sorted);
    }
    const words = normalize(query).trim().split(/\s+/).filter(Boolean);
    return Uint32Array.from(
      words.length
        ? sorted.filter((i) =>
            words.every((word) => {
              let position = 0;
              for (const char of this.rows[i].text) {
                if (char === word[position]) position++;
                if (position === word.length) return true;
              }
              return false;
            }),
          )
        : sorted,
    );
  }
}
