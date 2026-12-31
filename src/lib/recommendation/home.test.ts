import { invoke } from '@tauri-apps/api/core';
import { expect, it, vi } from 'vitest';
import type { Track } from '$lib/types/music';
import { home, homeMixes, listeningTime, pickHomeTracks, visibleHomeMixes, type HomeMix } from './home.svelte';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));

it('refreshes the catalogue again when membership changes during a read', async () => {
  const pending = Promise.withResolvers<unknown>();
  const fresh = { recent: [], recentlyAdded: [{ id: 'new' }] };
  vi.mocked(invoke).mockReturnValueOnce(pending.promise).mockResolvedValueOnce(fresh);
  void home.refreshCatalogue();
  const updated = home.refreshCatalogue();
  pending.resolve({ recent: [], recentlyAdded: [] });
  await updated;
  expect(home.catalogue).toEqual(fresh);
});

it('reads listening stats again after changes during a pending request', async () => {
  const pending = Promise.withResolvers<unknown>();
  const fresh = { onRepeat: [{ id: 'new' }], rediscover: [] };
  vi.mocked(invoke).mockReturnValueOnce(pending.promise).mockResolvedValueOnce(fresh);
  void home.refreshListening();
  void home.refreshListening();
  const updated = home.refreshListening();
  pending.reject(new Error('old request failed'));
  await updated;
  expect(home.listening).toEqual(fresh);
  expect(invoke).toHaveBeenCalledTimes(2);
});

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
  homeMixes.load('enabled', true, timestamp);
  homeMixes.load('enabled', true, timestamp);
  expect(invoke).toHaveBeenCalledTimes(1);
  homeMixes.cancel();
  response.resolve([{ id: 'one', theme: null, anchors: [], tracks: [{ id: 'one' } as Track] }]);
  await response.promise;
  expect(homeMixes.result).toBeUndefined();
});

it('keeps ranked tracks when shelf priority changes and validates only the visible subset', async () => {
  const tracks = ['a', 'b', 'c'].map((id) => ({ id, youtubeId: id }) as Track);
  const ranked = [{ id: 'mix', theme: null, anchors: [], tracks }];
  vi.mocked(invoke).mockResolvedValueOnce(ranked);
  homeMixes.load('daily', true, Date.now());
  await vi.waitFor(() => expect(homeMixes.result?.mixes).toEqual(ranked));
  const [visible] = visibleHomeMixes(homeMixes.result!.mixes, new Set(['a']));
  vi.mocked(invoke).mockResolvedValueOnce([tracks[2]]);
  await expect(homeMixes.validate(visible, true)).resolves.toEqual([tracks[2]]);
  expect(invoke).toHaveBeenLastCalledWith('home_mix_tracks', { ids: ['b', 'c'], online: true });
  expect(visibleHomeMixes(homeMixes.result!.mixes, new Set(['c']))[0].tracks).toEqual([tracks[0]]);
  homeMixes.cancel();
});

it('keeps refreshed mix metadata when an older dialog check finishes after Play Mix', async () => {
  const original = { id: 'a', youtubeId: 'a', title: 'Old' } as Track;
  const mix = { id: 'mix', theme: null, anchors: [], tracks: [original] };
  const fresh = { ...original, title: 'Updated', downloaded: true };
  const pending = Promise.withResolvers<Track[]>();
  vi.mocked(invoke).mockResolvedValueOnce([mix]);
  homeMixes.load('daily', true, Date.now());
  await vi.waitFor(() => expect(homeMixes.result?.mixes).toEqual([mix]));

  vi.mocked(invoke).mockReturnValueOnce(pending.promise).mockResolvedValueOnce([fresh]);
  const opening = homeMixes.validate(mix, true);
  await expect(homeMixes.validate(mix, true)).resolves.toEqual([fresh]);
  pending.resolve([]);
  await expect(opening).resolves.toBeUndefined();
  expect(homeMixes.result?.mixes[0].tracks).toEqual([fresh]);
  homeMixes.cancel();
});

it('keeps the cached mix if settings return to its key during a pending refresh', async () => {
  const ranked = [{ id: 'mix', theme: null, anchors: [], tracks: [{ id: 'a' } as Track] }];
  const timestamp = Date.now();
  const pending = Promise.withResolvers<HomeMix[]>();
  vi.mocked(invoke).mockResolvedValueOnce(ranked).mockReturnValueOnce(pending.promise);
  homeMixes.load('online', true, timestamp);
  await vi.waitFor(() => expect(homeMixes.result?.key).toBe('online'));
  homeMixes.load('offline', false, timestamp);
  homeMixes.load('online', true, timestamp);
  pending.resolve([]);
  await pending.promise;
  expect(homeMixes.result?.mixes).toEqual(ranked);
  homeMixes.cancel();
});

it.each(['catalogue removal', 'playback validation'])('retries an empty mix cache after %s', async (source) => {
  const original = { id: 'mix', theme: null, anchors: [], tracks: [{ id: 'a', youtubeId: 'a' } as Track] };
  const replacement = { ...original, tracks: [{ id: 'b', youtubeId: 'b' } as Track] };
  vi.mocked(invoke).mockResolvedValueOnce([original]);
  homeMixes.load('daily', true, Date.now());
  await vi.waitFor(() => expect(homeMixes.result?.mixes).toEqual([original]));
  const retryAt = homeMixes.result!.checkedAt + 60_000;

  if (source === 'catalogue removal') {
    homeMixes.removeTracks(['a']);
  } else {
    vi.mocked(invoke).mockResolvedValueOnce([]);
    await homeMixes.validate(original, true);
  }
  expect(homeMixes.result?.mixes).toEqual([]);

  const calls = vi.mocked(invoke).mock.calls.length;
  vi.mocked(invoke).mockResolvedValueOnce([replacement]);
  homeMixes.load('daily', true, retryAt - 1);
  expect(invoke).toHaveBeenCalledTimes(calls);
  homeMixes.load('daily', true, retryAt);
  await vi.waitFor(() => expect(homeMixes.result?.mixes).toEqual([replacement]));
  homeMixes.cancel();
});
