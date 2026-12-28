import { afterEach, expect, it, vi } from 'vitest';
import { downloads } from '$lib/downloads/downloads.svelte';
import { online } from '$lib/stores/online.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { preferences } from '$lib/stores/preferences.svelte';
import { library } from '$lib/stores/library.svelte';
import { refreshCatalogue, replaceCatalogueTrack } from './catalogue';

afterEach(() => {
  vi.restoreAllMocks();
  online.results = [];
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
