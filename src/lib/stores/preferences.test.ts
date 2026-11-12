import { beforeEach, expect, it, vi } from 'vitest';
import { PreferencesStore } from './preferences.svelte';
import { invoke } from '@tauri-apps/api/core';
vi.mock('@tauri-apps/api/path', () => ({ downloadDir: vi.fn(async () => '/os/downloads') }));
beforeEach(() => localStorage.clear());
it('persists sorting, close behavior and optional bounded cache', async () => {
  const store = new PreferencesStore();
  store.restore();
  expect(store.value).toMatchObject({ cacheEnabled: true, cacheLimit: 500, closeBehavior: 'tray' });
  store.update({
    sortField: 'album',
    sortOrder: 'desc',
    cacheLimit: 0,
    cacheEnabled: false,
    closeBehavior: 'quit',
  });
  const restored = new PreferencesStore();
  restored.restore();
  expect(restored.value).toEqual(store.value);
  expect(() => restored.update({ cacheLimit: -1 })).toThrow();
});
it('recovers invalid individual preferences without losing valid ones', () => {
  localStorage.setItem(
    'resonance.v1.preferences',
    JSON.stringify({
      sortField: 'invalid',
      cacheLimit: -1,
      closeBehavior: 'invalid',
    }),
  );
  const store = new PreferencesStore();
  store.restore();
  expect(store.value).toMatchObject({
    sortField: 'title',
    cacheLimit: 500,
    closeBehavior: 'tray',
  });
});

it('refreshes storage usage after queued cache configuration completes', async () => {
  const store = new PreferencesStore();
  let finish!: () => void;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'configure_audio_cache') {
      await new Promise<void>((resolve) => {
        finish = resolve;
      });
      return { tracks: 0, bytes: 0 };
    }
    return { tracks: 2, bytes: 2048 };
  });
  const configure = store.syncCache();
  const refresh = store.refreshCacheStatus();
  await vi.waitFor(() => expect(finish).toBeTypeOf('function'));
  expect(store.cacheStatus).toBeNull();
  finish();
  await Promise.all([configure, refresh]);
  expect(store.cacheStatus).toEqual({ tracks: 2, bytes: 2048 });
});
