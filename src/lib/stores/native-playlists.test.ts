import { beforeEach, expect, it, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
import { invoke } from '@tauri-apps/api/core';
import { PlaylistStore } from './playlists.svelte';
import { library } from './library.svelte';
const song = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube' as const,
  title: 'Song',
  duration: 30,
};
beforeEach(() => {
  localStorage.clear();
  vi.mocked(invoke).mockReset();
});
it('serializes incremental mutations and reads exact membership without copying playlist tracks', async () => {
  const store = new PlaylistStore();
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === 'playlist_memberships'
      ? ['mix']
      : command === 'library_tracks'
        ? [{ ...song, inLibrary: true, isFavorite: false }]
        : [{ id: 'mix', name: 'Mix', tracks: [], trackCount: 1 }],
  );
  store.rename('mix', 'Mix');
  store.add('mix', song);
  await store.loadMembership(song);
  expect(store.contains('mix', song)).toBe(true);
  expect(store.items[0].tracks).toEqual([]);
  expect(library.isInLibrary(song)).toBe(true);
  expect(vi.mocked(invoke).mock.calls.map((c) => c[0])).toEqual([
    'playlist_mutate',
    'undo_history',
    'playlist_mutate',
    'library_tracks',
    'undo_history',
    'playlist_memberships',
  ]);
  expect(localStorage.getItem('resonance.v1.playlists')).toBeNull();
});
it('clears cached membership and reloads summaries after a library removal', async () => {
  const store = new PlaylistStore();
  store.items = [{ id: 'mix', name: 'Mix', tracks: [], trackCount: 1 }];
  vi.mocked(invoke).mockResolvedValueOnce(['mix']);
  await store.loadMembership(song);
  expect(store.contains('mix', song)).toBe(true);
  vi.mocked(invoke).mockResolvedValueOnce([{ id: 'mix', name: 'Mix', tracks: [], trackCount: 0 }]);
  await store.refreshAfterRemoval(song);
  expect(store.contains('mix', song)).toBe(false);
  expect(store.items[0].trackCount).toBe(0);
  expect(invoke).toHaveBeenLastCalledWith('playlist_catalogue');
});
it('loads playlist audio in bounded batches only for an explicit queue action', async () => {
  const store = new PlaylistStore();
  vi.mocked(invoke).mockImplementation(async (_command, args) => {
    const offset = (args as { query: { offset: number } }).query.offset;
    return { tracks: Array.from({ length: offset === 0 ? 200 : 5 }, () => song), total: 205 };
  });
  expect(await store.allTracks('mix')).toHaveLength(205);
  expect(invoke).toHaveBeenNthCalledWith(1, 'library_query', {
    query: { playlistId: 'mix', offset: 0, limit: 200 },
  });
  expect(invoke).toHaveBeenNthCalledWith(2, 'library_query', {
    query: { playlistId: 'mix', offset: 200, limit: 200 },
  });
});
