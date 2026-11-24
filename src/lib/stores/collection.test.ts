import { beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { CollectionStore } from './collection.svelte';
const song = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube' as const,
  title: 'Song',
  duration: 1,
};
beforeEach(() => {
  vi.mocked(invoke).mockReset();
});
it('retains the visible page while loading and rejects stale IPC completions', async () => {
  const pending: ((v: unknown) => void)[] = [];
  vi.mocked(invoke).mockImplementation(() => new Promise((resolve) => pending.push(resolve)));
  const store = new CollectionStore();
  store.tracks = [song];
  const old = store.load('library', 'old', 'title', 'asc');
  const latest = store.load('library', 'latest', 'title', 'asc', 200);
  expect(store.tracks).toEqual([song]);
  expect(store.busy).toBe(true);
  pending[1]({ tracks: [{ ...song, title: 'Latest' }], total: 100000, offset: 200 });
  await latest;
  pending[0]({ tracks: [{ ...song, title: 'Stale' }], total: 1, offset: 0 });
  await old;
  expect(store.tracks[0].title).toBe('Latest');
  expect(store.total).toBe(100000);
  expect(invoke).toHaveBeenLastCalledWith('library_query', {
    query: {
      scope: 'library',
      offlineOnly: false,
      search: 'latest',
      sort: 'title',
      descending: false,
      offset: 200,
      limit: 200,
    },
  });
});
it('returns to a valid last page after deletion and discards work after navigation', async () => {
  vi.mocked(invoke)
    .mockResolvedValueOnce({ tracks: [], total: 200, offset: 200 })
    .mockResolvedValueOnce({ tracks: [song], total: 200, offset: 0 });
  const store = new CollectionStore();
  await store.load('favorites', '', 'title', 'asc', 200);
  expect(store.offset).toBe(0);
  expect(store.tracks).toEqual([song]);
  let finish!: (v: unknown) => void;
  vi.mocked(invoke).mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
  const pending = store.load('library', '', 'title', 'asc');
  store.cancel();
  expect(store.busy).toBe(false);
  finish({ tracks: [], total: 0, offset: 0 });
  await pending;
  expect(store.tracks).toEqual([song]);
});

it('queries downloaded tracks with offline paging without replacing the Collections snapshot', async () => {
  const collections = new CollectionStore();
  vi.mocked(invoke).mockResolvedValueOnce({ tracks: [song], total: 1, offset: 0 });
  await collections.load('library', '', 'title', 'asc');
  const offline = {
    ...song,
    id: 'youtube:12345678901',
    youtubeId: '12345678901',
    downloaded: true,
  };
  vi.mocked(invoke)
    .mockResolvedValueOnce({ tracks: [], total: 200, offset: 200 })
    .mockResolvedValueOnce({ tracks: [offline], total: 200, offset: 0 });
  const store = new CollectionStore();
  await store.load('downloaded', 'Song', 'title', 'asc', 200);
  expect(invoke).toHaveBeenLastCalledWith('library_query', {
    query: {
      scope: 'library',
      search: 'Song',
      sort: 'title',
      descending: false,
      offset: 0,
      limit: 200,
      offlineOnly: true,
    },
  });
  expect(store.offset).toBe(0);
  expect(store.tracks).toEqual([offline]);
  expect(collections.tracks).toEqual([song]);
});

it('keeps a stable scroll key on refresh and changes it for search, sorting and pagination', async () => {
  vi.mocked(invoke).mockImplementation((_command, args) =>
    Promise.resolve({
      tracks: [song],
      total: 1000,
      offset: (args as { query: { offset: number } }).query.offset,
    }),
  );
  const store = new CollectionStore();
  await store.load('library', '', 'title', 'asc');
  const initial = store.queryKey;
  await store.load('library', '', 'title', 'asc');
  expect(store.queryKey).toBe(initial);
  await store.load('library', 'Song', 'title', 'asc');
  expect(store.queryKey).not.toBe(initial);
  const searched = store.queryKey;
  await store.load('library', 'Song', 'title', 'desc');
  expect(store.queryKey).not.toBe(searched);
  const sorted = store.queryKey;
  await store.load('library', 'Song', 'title', 'desc', 200);
  expect(store.queryKey).not.toBe(sorted);
});
