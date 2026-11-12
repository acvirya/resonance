import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { PlayerStore } from './player.svelte';
import { isPlayable, trackIdentity } from '$lib/services/tracks';
it('rejects arbitrary external audio and uses source identity even when a managed path exists', async () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockReset();
  expect(
    await store.loadTrack({
      id: 'external',
      source: 'local',
      title: 'External',
      duration: 10,
      filePath: '/external.wav',
    }),
  ).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
  const track = {
    id: 'youtube:abcdefghijk',
    youtubeId: 'abcdefghijk',
    source: 'youtube' as const,
    title: 'Song',
    duration: 10,
    filePath: '/private/hash.opus',
  };
  expect(isPlayable(track)).toBe(true);
  expect(trackIdentity(track)).toBe('youtube:abcdefghijk');
  store.dispose();
});
it('clamps volume and rejects stale seeks before resolving any source', async () => {
  const store = new PlayerStore();
  expect(await store.seek(2, 'youtube:other______')).toBe(false);
  store.setVolume(500);
  expect(store.volume).toBe(100);
  store.setVolume(NaN);
  expect(store.volume).toBe(100);
  store.dispose();
});

it('restores a position without requesting or playing audio', () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockClear();
  store.restorePosition(23);
  store.restorePosition(NaN);
  expect(store.currentTime).toBe(23);
  expect(store.isPlaying).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
  store.dispose();
});
