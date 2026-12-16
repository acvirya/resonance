import { invoke } from '@tauri-apps/api/core';
import { expect, it, vi } from 'vitest';
import type { Track } from '$lib/types/music';
import { homeMixes, listeningTime, pickHomeTracks, type HomeMix } from './home.svelte';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

it('caps each shelf and reserves distinct tracks for higher priority shelves', () => {
  const tracks = Array.from({ length: 12 }, (_, index) => ({ track: { id: String(index) } as Track }));
  const seen = new Set(['0']);
  expect(pickHomeTracks(tracks, seen)).toEqual(tracks.slice(1, 7));
  expect(pickHomeTracks(tracks, seen)).toEqual(tracks.slice(7));
});

it('formats subminute, minute and hour totals', () => {
  expect([59_000, 60_000, 3_900_000].map(listeningTime)).toEqual(['59s', '1m', '1h 5m']);
});

it('deduplicates mix requests and discards late results after switching recommendations off', async () => {
  const response = Promise.withResolvers<HomeMix[]>();
  vi.mocked(invoke).mockReturnValueOnce(response.promise);
  const timestamp = Date.now();
  homeMixes.load('enabled', true, new Set(), timestamp);
  homeMixes.load('enabled', true, new Set(), timestamp);
  expect(invoke).toHaveBeenCalledTimes(1);
  homeMixes.cancel();
  response.resolve([{ id: 'one', theme: null, anchors: [], tracks: [{ id: 'one' } as Track] }]);
  await response.promise;
  expect(homeMixes.result).toBeUndefined();
});
