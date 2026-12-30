import { afterEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { downloads } from '$lib/downloads/downloads.svelte';
import { online } from '$lib/stores/online.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { preferences } from '$lib/stores/preferences.svelte';
import { library } from '$lib/stores/library.svelte';
import { refreshCatalogue, refreshMetadataTrack, replaceCatalogueTrack } from './catalogue';

afterEach(() => {
  vi.restoreAllMocks();
  online.results = [];
});

it('does not roll back a newer catalogue mutation when a metadata read finishes', async () => {
  const song = { id: 'youtube:abcdefghijk', youtubeId: 'abcdefghijk', source: 'youtube' as const,
    title: 'Song', duration: 5, isFavorite: false };
  online.results = [song];
  const pending = Promise.withResolvers<typeof song[]>();
  vi.mocked(invoke).mockReturnValueOnce(pending.promise);
  const read = refreshMetadataTrack(song.youtubeId);
  const saved = { ...song, title: 'Edited', isFavorite: true };
  replaceCatalogueTrack(saved);
  pending.resolve([song]);
  await read;
  expect(library.snapshot(song)).toEqual(saved);
  expect(online.results).toEqual([saved]);
});

it.each([true, false])('uses the newest metadata event even if the first read finishes first (%s)', async (olderFirst) => {
  const song = { id: 'youtube:abcdefghij0', youtubeId: 'abcdefghij0', source: 'youtube' as const,
    title: 'Song', duration: 5 };
  const pending = Promise.withResolvers<typeof song[]>();
  const latest = Promise.withResolvers<typeof song[]>();
  vi.mocked(invoke).mockReturnValueOnce(pending.promise).mockReturnValueOnce(latest.promise);
  const first = refreshMetadataTrack(song.youtubeId);
  const second = refreshMetadataTrack(song.youtubeId);
  if (olderFirst) {
    pending.resolve([song]);
    await first;
  }
  const updated = { ...song, title: 'Latest' };
  latest.resolve([updated]);
  await second;
  pending.resolve([song]);
  await first;
  expect(library.snapshot(song)).toEqual(updated);
});

it('clears deleted metadata and asset flags when a full catalogue row replaces an old result', () => {
  const song = { id: 'reset', source: 'youtube' as const, title: 'Source', duration: 5 };
  const old = { ...song, downloaded: true, inLibrary: true, filePath: 'old.opus', sessionTitles: [] };
  library.remember(old);
  online.results = [old];
  const saved = { ...song, downloaded: false, inLibrary: false };
  replaceCatalogueTrack(saved);
  expect(library.snapshot(song)).toEqual(saved);
  expect(online.results).toEqual([saved]);
});

it('updates track views and finishes independent reads even if playlist summaries fail', async () => {
  const song = { id: 'video', source: 'youtube' as const, title: 'Original', duration: 5 };
  online.results = [song];
  vi.spyOn(playlists, 'hydrate').mockRejectedValue(new Error('playlist unavailable'));
  const cache = vi.spyOn(preferences, 'refreshCacheStatus').mockResolvedValue();
  let finish!: () => void;
  vi.spyOn(downloads, 'reconcile').mockImplementation(
    () => new Promise((resolve) => (finish = resolve)),
  );
  let settled = false;
  const refresh = refreshCatalogue([{ ...song, title: 'Updated' }]).finally(() => {
    settled = true;
  });
  const rejected = expect(refresh).rejects.toThrow('playlist unavailable');
  await vi.waitFor(() => expect(finish).toBeDefined());
  expect(online.results[0].title).toBe('Updated');
  expect(cache).toHaveBeenCalledOnce();
  expect(settled).toBe(false);
  finish();
  await rejected;
});
