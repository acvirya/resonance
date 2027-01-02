import { invoke } from '@tauri-apps/api/core';
import { afterEach, expect, it, vi } from 'vitest';
import { connectivity } from '$lib/stores/connectivity.svelte';
import type { Track } from '$lib/types/music';
import { HomeDiscovery } from './home-discovery.svelte';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }));
vi.mock('$lib/services/error-log', () => ({ recordError: vi.fn() }));

const id = (index: number) => `song${String(index).padStart(7, '0')}`;
const song = (index: number, inLibrary = false): Track => ({
  id: id(index), youtubeId: id(index), title: `Song ${index}`, source: 'youtube', duration: 90, inLibrary,
});

afterEach(() => {
  vi.resetAllMocks();
  vi.restoreAllMocks();
  connectivity.online = true;
});

it('discovers the first listening history without restarting or replacing a loaded batch', async () => {
  vi.mocked(invoke).mockResolvedValueOnce([])
    .mockResolvedValueOnce([id(0)])
    .mockResolvedValueOnce({ tracks: [song(1)] });
  const discovery = new HomeDiscovery();
  await discovery.refreshEmptyHistory();
  expect(invoke).not.toHaveBeenCalled();
  await discovery.start();
  expect(discovery.hasMore).toBe(false);
  await Promise.all([discovery.refreshEmptyHistory(), discovery.refreshEmptyHistory()]);
  await discovery.refreshEmptyHistory();
  expect(discovery.tracks).toEqual([song(1)]);
  expect(invoke).toHaveBeenCalledTimes(3);
});

it('shuffles up to ten seeds and makes a single initial request', async () => {
  vi.spyOn(Math, 'random').mockReturnValue(0);
  const remote = Promise.withResolvers<{ tracks: Track[] }>();
  vi.mocked(invoke).mockResolvedValueOnce(Array.from({ length: 12 }, (_, index) => id(index)))
    .mockReturnValueOnce(remote.promise)
    .mockResolvedValue({ tracks: [] });
  const discovery = new HomeDiscovery();
  const initial = discovery.start();
  await vi.waitFor(() => expect(invoke).toHaveBeenLastCalledWith('online_radio', { youtubeId: id(1), continuation: null, interactive: false }));
  await Promise.all([discovery.start(), discovery.loadMore()]);
  expect(invoke).toHaveBeenCalledTimes(2);
  remote.resolve({ tracks: [song(20), song(20), song(21, true)] });
  await initial;
  expect(discovery.tracks).toEqual([song(20)]);
  vi.mocked(invoke).mockResolvedValueOnce({ tracks: [song(20), song(22)] });
  for (let index = 0; index < 12; index++) await discovery.loadMore();
  expect(discovery.tracks).toEqual([song(20), song(22)]);
  expect(discovery.hasMore).toBe(false);
  expect(invoke).toHaveBeenCalledTimes(11);
  expect(vi.mocked(invoke).mock.calls.slice(1).map(([, args]) => args)).toEqual(
    [...Array.from({ length: 9 }, (_, index) => id(index + 1)), id(0)]
      .map((youtubeId, index) => ({ youtubeId, continuation: null, interactive: index > 0 })),
  );
});

it('keeps seeds available while offline and can load the next seed after a failed request', async () => {
  connectivity.online = false;
  vi.mocked(invoke).mockResolvedValueOnce([id(0), id(1)]).mockRejectedValueOnce('unavailable')
    .mockResolvedValueOnce({ tracks: [song(20)] });
  const discovery = new HomeDiscovery();
  await discovery.start();
  expect(discovery.hasMore).toBe(true);
  expect(invoke).toHaveBeenCalledTimes(1);
  connectivity.online = true;
  await discovery.loadMore();
  expect(discovery.error).toBe('radio');
  expect(discovery.hasMore).toBe(true);
  await discovery.loadMore();
  expect(discovery.error).toBeNull();
  expect(discovery.tracks).toEqual([song(20)]);
  expect(vi.mocked(invoke).mock.calls[2]?.[1]).not.toEqual(vi.mocked(invoke).mock.calls[1]?.[1]);
});

it('retries the first discovery request without consuming a seed', async () => {
  vi.useFakeTimers();
  try {
    vi.mocked(invoke).mockResolvedValueOnce([id(0)]).mockRejectedValueOnce('network unavailable')
      .mockResolvedValueOnce({ tracks: [song(20)] });
    const discovery = new HomeDiscovery();
    const started = discovery.start();
    await vi.advanceTimersByTimeAsync(30_000);
    await started;
    expect(discovery.tracks).toEqual([song(20)]);
    expect(discovery.hasMore).toBe(false);
  } finally {
    vi.useRealTimers();
  }
});

it('can retry the final seed after a failed radio request', async () => {
  vi.mocked(invoke).mockResolvedValueOnce([id(0)]).mockRejectedValueOnce('HTTP Error 503')
    .mockResolvedValueOnce({ tracks: [song(20)] });
  const discovery = new HomeDiscovery();
  await discovery.start();
  expect(discovery.hasMore).toBe(true);

  await discovery.loadMore();

  expect(invoke).toHaveBeenLastCalledWith('online_radio', { youtubeId: id(0), continuation: null, interactive: true });
  expect(discovery.tracks).toEqual([song(20)]);
  expect(discovery.hasMore).toBe(false);
});
