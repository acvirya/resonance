import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { LibraryStore } from './library.svelte';
import { playlists } from './playlists.svelte';
import { toasts } from './toasts.svelte';
const track = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube' as const,
  title: 'Song',
  duration: 10,
};
beforeEach(() => {
  vi.mocked(invoke).mockReset();
  playlists.items = [];
});
afterEach(() => toasts.clear());
it('uses the authoritative favorite result including automatic library membership', async () => {
  const store = new LibraryStore();
  vi.mocked(invoke).mockResolvedValue({ ...track, isFavorite: true, inLibrary: true });
  await store.action(track, 'favorite');
  expect(store.isFavorite(track.id)).toBe(true);
  expect(store.isInLibrary(track)).toBe(true);
  expect(store.tracks).toEqual([]);
  vi.mocked(invoke).mockResolvedValue({ ...track, isFavorite: true, inLibrary: true });
  await store.add(track);
  expect(store.isInLibrary(track)).toBe(true);
});
it('removes the managed download and clears favorites and playlist references', async () => {
  const store = new LibraryStore();
  const downloaded = {
    ...track,
    isFavorite: true,
    inLibrary: true,
    downloaded: true,
    filePath: '/private/hash.opus',
  };
  store.setTracks([downloaded]);
  store.favoriteTracks = [downloaded];
  playlists.items = [{ id: 'mix', name: 'Mix', tracks: [downloaded] }];
  vi.mocked(invoke).mockResolvedValue(undefined);
  await store.remove(downloaded);
  expect(invoke).toHaveBeenCalledWith('library_remove', { youtubeId: 'abcdefghijk' });
  expect(store.isInLibrary(downloaded)).toBe(false);
  expect(store.isFavorite(track.id)).toBe(false);
  expect(store.tracks[0].filePath).toBeUndefined();
  expect(store.favoriteTracks).toEqual([]);
  expect(playlists.items[0].tracks).toEqual([]);
});
it('preserves membership and favorite state when removal fails', async () => {
  const store = new LibraryStore();
  const saved = { ...track, inLibrary: true, isFavorite: true };
  store.setTracks([saved]);
  vi.mocked(invoke).mockRejectedValue('locked');
  expect(await store.remove(track)).toBe(false);
  expect(store.isInLibrary(track)).toBe(true);
  expect(store.isFavorite(track.id)).toBe(true);
});
it('waits for a pending favorite before removing so it cannot restore deleted membership', async () => {
  const store = new LibraryStore();
  let finish!: (value: typeof track & { inLibrary: boolean; isFavorite: boolean }) => void;
  vi.mocked(invoke).mockImplementation((command) =>
    command === 'library_action'
      ? new Promise((resolve) => {
          finish = resolve;
        })
      : Promise.resolve(undefined),
  );
  const favorite = store.action(track, 'favorite');
  await vi.waitFor(() => expect(finish).toBeDefined());
  const removal = store.remove(track);
  expect(invoke).not.toHaveBeenCalledWith('library_remove', expect.anything());
  finish({ ...track, inLibrary: true, isFavorite: true });
  await favorite;
  expect(await removal).toBe(true);
  expect(store.isInLibrary(track)).toBe(false);
  expect(store.isFavorite(track.id)).toBe(false);
});
it('keeps managed asset flags when enrichment supplies only remote metadata', () => {
  const store = new LibraryStore();
  store.setTracks([
    { ...track, inLibrary: true, downloaded: true, filePath: '/private/hash.opus' },
  ]);
  store.replaceTrack({ ...track, title: 'Music title' });
  expect(store.tracks[0]).toMatchObject({
    title: 'Music title',
    downloaded: true,
    inLibrary: true,
    filePath: '/private/hash.opus',
  });
});
it('serializes toggles and recovers after a failed database write', async () => {
  const store = new LibraryStore();
  vi.mocked(invoke)
    .mockRejectedValueOnce('locked')
    .mockResolvedValueOnce({ ...track, isFavorite: true });
  await expect(store.action(track, 'favorite')).rejects.toBe('locked');
  await store.action(track, 'favorite');
  expect(store.isFavorite(track.id)).toBe(true);
});
