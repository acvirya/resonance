import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { CollectionStore } from './collection.svelte';

it('queries only the requested offline range using the chosen filter and sort', async () => {
  const song = {
    id: 'youtube:abcdefghijk',
    youtubeId: 'abcdefghijk',
    source: 'youtube',
    title: 'Song',
    duration: 1,
    downloaded: true,
  };
  vi.mocked(invoke)
    .mockReset()
    .mockResolvedValue({ tracks: [song], total: 100000, offset: 5000 });
  const collection = new CollectionStore();
  collection.configure(
    { scope: 'library', offlineOnly: true, search: 'Song', sort: 'artist', descending: true },
    5000,
  );
  await vi.waitFor(() => expect(collection.get(5000)).toEqual(song));
  expect(invoke).toHaveBeenCalledExactlyOnceWith('library_query', {
    query: {
      scope: 'library',
      offlineOnly: true,
      search: 'Song',
      sort: 'artist',
      descending: true,
      offset: 5000,
      limit: 200,
    },
  });
  collection.stop();
});
