import { expect, it } from 'vitest';
import type { Track } from '$lib/types/music';
import { listeningTime, pickHomeTracks } from './home.svelte';

it('caps each shelf and reserves distinct tracks for higher priority shelves', () => {
  const tracks = Array.from({ length: 12 }, (_, index) => ({ track: { id: String(index) } as Track }));
  const seen = new Set(['0']);
  expect(pickHomeTracks(tracks, seen)).toEqual(tracks.slice(1, 7));
  expect(pickHomeTracks(tracks, seen)).toEqual(tracks.slice(7));
});

it('formats subminute, minute and hour totals', () => {
  expect([59_000, 60_000, 3_900_000].map(listeningTime)).toEqual(['59s', '1m', '1h 5m']);
});
