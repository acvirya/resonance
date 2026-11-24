import { afterEach, expect, it, vi } from 'vitest';
import { downloads } from '$lib/downloads/downloads.svelte';
import { online } from '$lib/stores/online.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { preferences } from '$lib/stores/preferences.svelte';
import { refreshCatalogue } from './catalogue';

afterEach(() => {
  vi.restoreAllMocks();
  online.results = [];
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
