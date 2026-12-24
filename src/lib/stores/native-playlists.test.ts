import { beforeEach, expect, it, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
import { invoke } from '@tauri-apps/api/core';
import { PlaylistStore } from './playlists.svelte';
import { library } from './library.svelte';
import { toasts } from './toasts.svelte';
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
it('finishes a pending summary read before publishing a newer playlist mutation', async () => {
  const store = new PlaylistStore();
  let finish!: (items: unknown[]) => void;
  const updated = { id: 'mix', name: 'Renamed', tracks: [], trackCount: 1 };
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'playlist_catalogue')
      return new Promise((resolve) => {
        finish = resolve;
      });
    if (command === 'playlist_mutate') return [updated];
    if (command === 'playlist_memberships_many') return { abcdefghijk: ['mix'] };
    return [];
  });
  const initial = store.hydrate();
  const rename = store.rename('mix', 'Renamed');
  const membership = store.containingPlaylists([song]);
  await vi.waitFor(() => expect(finish).toBeDefined());
  expect(invoke).toHaveBeenCalledTimes(1);
  finish([{ ...updated, name: 'Old' }]);
  await initial;
  await rename;
  expect(await membership).toEqual(new Set(['mix']));
  expect(store.items).toEqual([updated]);
});
it('creates a playlist and adds a single track with one catalogue mutation', async () => {
  const store = new PlaylistStore();
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === 'track_batch' ? { changeId: 'event', tracks: [{ ...song, inLibrary: true }] } : [],
  );
  await store.changeTracks([song], 'playlist-add', undefined, 'Mix');
  expect(invoke).toHaveBeenCalledWith('track_batch', {
    tracks: [song],
    action: 'playlist-add',
    newPlaylistName: 'Mix',
  });
  expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'track_batch')).toHaveLength(1);
  expect(invoke).not.toHaveBeenCalledWith('playlist_mutate', expect.anything());
  expect(library.isInLibrary(song)).toBe(true);
});
it('reports a failed summary refresh without presenting a committed playlist as unsaved', async () => {
  const store = new PlaylistStore();
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'playlist_catalogue') throw new Error('summary unavailable');
    return command === 'track_batch' ? { changeId: 'event', tracks: [song] } : [];
  });
  await store.changeTracks([song], 'playlist-add', undefined, 'Mix');
  expect(store.revision).toBe(1);
  expect(toasts.items.some((item) => item.message.includes('Playlist saved'))).toBe(true);
  expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'track_batch')).toHaveLength(1);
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
