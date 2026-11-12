import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { OnlineStore } from './online.svelte';
import type { Track } from '$lib/types/music';

it('enriches search results before playback with bounded concurrency and ignores stale or wrong identities', async () => {
  const store = new OnlineStore();
  const tracks: Track[] = Array.from({ length: 8 }, (_, i) => ({
    id: `youtube:${i}`,
    youtubeId: `${i}`,
    source: 'youtube',
    title: `Title ${i}`,
    duration: 0,
  }));
  let active = 0,
    maximum = 0;
  const finish: (() => void)[] = [];
  vi.mocked(invoke).mockImplementation((command, args) => {
    if (command === 'search_online') return Promise.resolve(tracks);
    active++;
    maximum = Math.max(maximum, active);
    return new Promise((resolve) =>
      finish.push(() => {
        active--;
        const track = tracks.find(
          (t) => t.youtubeId === (args as { youtubeId: string }).youtubeId,
        )!;
        resolve({ ...track, artist: 'Artist', album: 'Album', duration: 123, coverUrl: 'cover' });
      }),
    );
  });
  await store.search('music');
  expect(store.loading).toBe(false);
  expect(maximum).toBe(3);
  const resultVersion = store.resultVersion;
  finish.splice(0).forEach((fn) => fn());
  await vi.waitFor(() => expect(store.results[0].album).toBe('Album'));
  expect(store.results[0].duration).toBe(123);
  expect(store.resultVersion).toBe(resultVersion);
  await store.search('');
  finish.splice(0).forEach((fn) => fn());
  await Promise.resolve();
  expect(store.results).toEqual([]);
});

it('discards stale search responses and keeps the newest query', async () => {
  const store = new OnlineStore();
  let first!: (value: unknown) => void;
  vi.mocked(invoke)
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          first = resolve;
        }),
    )
    .mockResolvedValueOnce([{ id: 'new' }]);
  const old = store.search('old');
  await store.search('new');
  first([{ id: 'old' }]);
  await old;
  expect(store.results[0].id).toBe('new');
  expect(store.loading).toBe(false);
});
it('clears loading after failure and permits retry', async () => {
  const store = new OnlineStore();
  vi.mocked(invoke).mockRejectedValueOnce('offline').mockResolvedValueOnce([]);
  await store.search('test');
  expect(store.error).toBe('offline');
  expect(store.loading).toBe(false);
  await store.search('retry');
  expect(store.error).toBe('');
  expect(store.results).toEqual([]);
});

it('submits both-catalog searches without a provider flag and clears empty queries', async () => {
  const store = new OnlineStore();
  vi.mocked(invoke).mockResolvedValueOnce([{ id: 'song' }]);
  await store.search('  artist  ');
  expect(invoke).toHaveBeenLastCalledWith('search_online', { query: 'artist' });
  await store.search(' ');
  expect(store.results).toEqual([]);
  expect(store.searched).toBe(false);
});

it('looks up Music even for complete video snapshots, and keeps missing artist empty', async () => {
  const store = new OnlineStore();
  const video: Track = {
    id: 'youtube:abcdefghijk',
    youtubeId: 'abcdefghijk',
    source: 'youtube',
    title: 'Video Title',
    rawTitle: 'Video Title',
    artist: 'Existing Artist',
    album: 'Album',
    coverUrl: 'cover',
    duration: 120,
  };
  vi.mocked(invoke).mockImplementation((command) =>
    Promise.resolve(
      command === 'search_online'
        ? [video]
        : {
            ...video,
            title: 'Music Title',
            rawTitle: 'Music Title',
            artist: null,
            musicMetadata: true,
          },
    ),
  );
  await store.search('song');
  await vi.waitFor(() => expect(store.results[0].title).toBe('Music Title'));
  expect(invoke).toHaveBeenCalledWith('online_metadata', { youtubeId: video.youtubeId });
  expect(store.results[0].rawTitle).toBe('Music Title');
  expect(store.results[0].artist).toBeNull();
});
