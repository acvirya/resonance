import { beforeEach, expect, it, vi } from 'vitest';
import { PreferencesStore } from './preferences.svelte';
import { invoke } from '@tauri-apps/api/core';
import { undo } from './undo.svelte';
vi.mock('@tauri-apps/api/path', () => ({ downloadDir: vi.fn(async () => '/os/downloads') }));
beforeEach(() => {
  localStorage.clear();
  undo.entries = [];
});
it('persists prebuffer mode and bounds and rejects invalid ranges', () => {
  const store = new PreferencesStore();
  store.restore();
  expect(store.value.prebuffer).toEqual({ mode: 'range', minKiB: 256, maxKiB: 1024 });
  const prebuffer = { mode: 'full', minKiB: 128, maxKiB: 512 } as const;
  store.update({ prebuffer });
  const restored = new PreferencesStore();
  restored.restore();
  expect(restored.value.prebuffer).toEqual(prebuffer);
  for (const minKiB of [0, 128.5, 513, NaN]) {
    expect(() => restored.update({ prebuffer: { ...prebuffer, minKiB } })).toThrow();
  }
  expect(() => restored.update({ prebuffer: { ...prebuffer, maxKiB: 4097 } })).toThrow();
});

it('persists sorting, close behavior and optional bounded cache', async () => {
  const store = new PreferencesStore();
  store.restore();
  expect(store.value).toMatchObject({ cacheEnabled: true, cacheLimit: 500, closeBehavior: 'tray' });
  store.update({
    cacheGB: 1.5,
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
  for (const cacheGB of [-1, NaN, Infinity, 1025])
    expect(() => restored.update({ cacheGB })).toThrow();
  await store.syncCache();
  expect(invoke).toHaveBeenCalledWith('configure_audio_cache', {
    options: { enabled: false, limit: 0, maxBytes: 1.5 * 1024 ** 3 },
  });
});
it('recovers invalid individual preferences without losing valid ones', () => {
  localStorage.setItem(
    'resonance.v1.preferences',
    JSON.stringify({
      sortField: 'invalid',
      cacheLimit: -1,
      closeBehavior: 'invalid',
      automaticDownload: 'invalid',
    }),
  );
  const store = new PreferencesStore();
  store.restore();
  expect(store.value).toMatchObject({
    sortField: 'added',
    sortOrder: 'desc',
    cacheLimit: 500,
    closeBehavior: 'tray',
    automaticDownload: 'off',
  });
});

it('preserves the download folder in the legacy preferences across edits and Undo', async () => {
  const key = 'resonance.v1.preferences';
  const legacy = JSON.stringify({ downloadFolder: '/custom/downloads', closeBehavior: 'quit' });
  localStorage.setItem(key, legacy);
  const store = new PreferencesStore();
  store.restore();
  expect(store.value.closeBehavior).toBe('quit');

  store.update({ closeBehavior: 'tray' });
  store.setAutomaticDownload('favorites');
  const restored = new PreferencesStore();
  restored.restore();
  expect(restored.value).toMatchObject({ closeBehavior: 'tray', automaticDownload: 'favorites' });
  await undo.undo();
  expect(store.value).toMatchObject({ closeBehavior: 'quit', automaticDownload: 'favorites' });
  expect(localStorage.getItem(key)).toBe(legacy);
});

it('only records Undo after the settings were persisted', () => {
  const store = new PreferencesStore();
  const write = vi.spyOn(Storage.prototype, 'setItem').mockImplementationOnce(() => {
    throw new DOMException('Storage full', 'QuotaExceededError');
  });
  try {
    expect(() => store.update({ closeBehavior: 'quit' })).toThrow('Storage full');
    expect(store.value.closeBehavior).toBe('tray');
    expect(undo.entries).toHaveLength(0);
    store.update({ closeBehavior: 'quit' });
    expect(undo.latest?.label).toBe('Change settings');
  } finally {
    write.mockRestore();
  }
});
it('persists consent only from the dedicated automatic-download setting', () => {
  const store = new PreferencesStore();
  store.restore();
  expect(store.value.automaticDownload).toBe('off');
  store.setAutomaticDownload('favorites');
  const restored = new PreferencesStore();
  restored.restore();
  expect(restored.value.automaticDownload).toBe('favorites');
  restored.setAutomaticDownload('off');
  store.restore();
  expect(store.value.automaticDownload).toBe('off');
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

it('serializes cache clearing with preferences and coalesces repeated clicks', async () => {
  const store = new PreferencesStore();
  let finish!: () => void;
  const commands: string[] = [];
  vi.mocked(invoke).mockImplementation(async (command) => {
    commands.push(command);
    if (command === 'configure_audio_cache' && commands.length === 1)
      await new Promise<void>((resolve) => {
        finish = resolve;
      });
    return { tracks: command === 'clear_audio_cache' ? 0 : 2, bytes: 0 };
  });
  const configure = store.syncCache();
  const clear = store.clearCache();
  expect(store.clearCache()).toBe(clear);
  expect(store.clearingCache).toBe(true);
  const nextConfigure = store.syncCache();
  await vi.waitFor(() => expect(finish).toBeTypeOf('function'));
  expect(commands).toEqual(['configure_audio_cache']);
  finish();
  await Promise.all([configure, clear, nextConfigure]);
  expect(commands).toEqual(['configure_audio_cache', 'clear_audio_cache', 'configure_audio_cache']);
  expect(store.clearingCache).toBe(false);
  expect(store.value.cacheEnabled).toBe(true);
});

it('retains cache usage on clear failure and allows retry', async () => {
  const store = new PreferencesStore();
  store.cacheStatus = { tracks: 3, bytes: 1024 };
  vi.mocked(invoke).mockRejectedValueOnce(new Error('Storage busy'));
  await expect(store.clearCache()).rejects.toThrow('Storage busy');
  expect(store.clearingCache).toBe(false);
  expect(store.cacheStatus).toEqual({ tracks: 3, bytes: 1024 });
  vi.mocked(invoke).mockResolvedValueOnce({ tracks: 0, bytes: 0 });
  await store.clearCache();
  expect(store.cacheStatus).toEqual({ tracks: 0, bytes: 0 });
});

it('prevents a pending usage refresh from restoring stale counts after clear', async () => {
  const store = new PreferencesStore();
  let finish!: () => void;
  const commands: string[] = [];
  vi.mocked(invoke).mockImplementation(async (command) => {
    commands.push(command);
    if (command === 'audio_cache_status') {
      await new Promise<void>((resolve) => {
        finish = resolve;
      });
      return { tracks: 3, bytes: 1024 };
    }
    return { tracks: 0, bytes: 0 };
  });
  const refresh = store.refreshCacheStatus();
  const clear = store.clearCache();
  await vi.waitFor(() => expect(finish).toBeTypeOf('function'));
  expect(commands).toEqual(['audio_cache_status']);
  finish();
  await Promise.all([refresh, clear]);
  expect(store.cacheStatus).toEqual({ tracks: 0, bytes: 0 });
});
