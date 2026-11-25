import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { ArtistSearch } from './artist-search.svelte';

it('trims the query and preserves newer artist results when an older request finishes', async () => {
  const search = new ArtistSearch();
  let finish!: (value: unknown) => void;
  vi.mocked(invoke)
    .mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)))
    .mockResolvedValueOnce({ artists: [{ id: 'new' }], next: null });
  const earlier = search.search('old');
  expect(search.loading).toBe(true);
  await search.search('  new  ');
  expect(invoke).toHaveBeenLastCalledWith('search_online_artists', { query: 'new' });
  finish({ artists: [{ id: 'old' }], next: null });
  await earlier;
  expect(search.results).toEqual([{ id: 'new' }]);
  expect(search.loading).toBe(false);
});

it('recovers from a failed artist request and clears results without sending an empty query', async () => {
  const search = new ArtistSearch();
  vi.mocked(invoke)
    .mockRejectedValueOnce('offline')
    .mockResolvedValueOnce({ artists: [{ id: 'artist' }], next: null });
  await search.search('test');
  expect(search.error).toBe('offline');
  expect(search.loading).toBe(false);
  await search.search('test');
  expect(search.error).toBe('');
  expect(search.results).toEqual([{ id: 'artist' }]);
  const calls = vi.mocked(invoke).mock.calls.length;
  await search.search(' ');
  expect(search.results).toEqual([]);
  expect(search.query).toBe('');
  expect(invoke).toHaveBeenCalledTimes(calls);
});

it('passes each provider offset through Load more and deduplicates artists across batches', async () => {
  const search = new ArtistSearch();
  const cursor = { musicOffset: 20, channelsOffset: null };
  vi.mocked(invoke)
    .mockResolvedValueOnce({ artists: [{ id: 'first' }], next: cursor })
    .mockResolvedValueOnce({ artists: [{ id: 'first' }, { id: 'next' }], next: null });
  await search.search('artist');
  await search.loadMore();
  expect(invoke).toHaveBeenLastCalledWith('search_online_artists', { query: 'artist', cursor });
  expect(search.results.map((artist) => artist.id)).toEqual(['first', 'next']);
  expect(search.next).toBeNull();
});
