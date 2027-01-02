import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { catalogueSync } from './sync.svelte';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
vi.mock('$lib/services/catalogue', () => ({ refreshCatalogue: vi.fn() }));
vi.mock('$lib/stores/undo.svelte', () => ({ undo: { refresh: vi.fn() } }));
vi.mock('$lib/services/error-log', () => ({ recordError: vi.fn() }));

it('waits for the catalogue listener before starting automatic sync', async () => {
  const registration = Promise.withResolvers<() => void>();
  vi.mocked(listen).mockReturnValueOnce(registration.promise);
  vi.mocked(invoke).mockResolvedValue({ enabled: true, busy: false });
  vi.useFakeTimers();
  const disconnect = catalogueSync.connect();
  try {
    window.dispatchEvent(new Event('focus'));
    expect(invoke).not.toHaveBeenCalled();
    registration.resolve(vi.fn<() => void>());
    await registration.promise;
    await vi.advanceTimersByTimeAsync(1499);
    expect(invoke).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(invoke).toHaveBeenCalledWith('catalogue_sync_run', { automatic: true });
    await catalogueSync.run();
  } finally {
    disconnect();
    vi.useRealTimers();
  }
});

it('recovers a failed listener before permitting automatic sync', async () => {
  const stop = vi.fn();
  vi.mocked(listen)
    .mockRejectedValueOnce(new Error('Bridge unavailable'))
    .mockResolvedValueOnce(stop);
  vi.mocked(invoke).mockResolvedValue({ enabled: true, busy: false });
  vi.useFakeTimers();
  const disconnect = catalogueSync.connect();
  try {
    await vi.advanceTimersByTimeAsync(999);
    window.dispatchEvent(new Event('online'));
    expect(invoke).not.toHaveBeenCalled();
    expect(listen).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(1501);
    expect(listen).toHaveBeenCalledTimes(2);
    expect(invoke).toHaveBeenCalledWith('catalogue_sync_run', { automatic: true });
  } finally {
    disconnect();
    vi.useRealTimers();
  }
  expect(stop).toHaveBeenCalledOnce();
});

it('keeps listening without automatically publishing a partially migrated library', async () => {
  vi.mocked(invoke).mockClear();
  vi.mocked(listen).mockResolvedValueOnce(vi.fn());
  vi.useFakeTimers();
  const disconnect = catalogueSync.connect(false);
  try {
    await vi.advanceTimersByTimeAsync(900_000);
    window.dispatchEvent(new Event('online'));
    expect(invoke).not.toHaveBeenCalled();
    await catalogueSync.run(true);
    expect(invoke).toHaveBeenCalledWith('catalogue_sync_run', { automatic: false });
  } finally {
    disconnect();
    vi.useRealTimers();
  }
});

it('retries busy and failed runs and respects the last successful sync', async () => {
  const lastSync = Date.now();
  vi.mocked(invoke)
    .mockResolvedValueOnce({ enabled: true, busy: true, lastSync })
    .mockResolvedValueOnce({ enabled: true, busy: false, error: 'Offline' })
    .mockResolvedValueOnce({ enabled: true, busy: false, lastSync });
  await catalogueSync.run(true);
  await catalogueSync.run();
  await catalogueSync.run();
  await catalogueSync.run();
  expect(catalogueSync.status).toMatchObject({ busy: false, lastSync });
});

it('still reads status when a concurrent run rejects', async () => {
  const run = Promise.withResolvers<unknown>();
  vi.mocked(invoke)
    .mockReturnValueOnce(run.promise)
    .mockResolvedValueOnce({ enabled: true, busy: false, error: 'Connection lost' });
  const failed = expect(catalogueSync.run(true)).rejects.toThrow('Connection lost');
  const refresh = catalogueSync.refresh();
  run.reject(new Error('Connection lost'));
  await Promise.all([failed, refresh]);
  expect(catalogueSync.status).toMatchObject({ enabled: true, busy: false, error: 'Connection lost' });
});

it('reads current status after a concurrent run returns a busy snapshot', async () => {
  const run = Promise.withResolvers<unknown>();
  vi.mocked(invoke)
    .mockReturnValueOnce(run.promise)
    .mockResolvedValueOnce({ enabled: false, busy: false });
  const running = catalogueSync.run(true);
  const refresh = catalogueSync.refresh();
  run.resolve({ enabled: true, busy: true });
  await Promise.all([running, refresh]);
  expect(catalogueSync.status).toMatchObject({ enabled: false, busy: false });
});

it('retries an automatic connection failure once the network is available', async () => {
  catalogueSync.status = undefined;
  vi.useFakeTimers();
  vi.mocked(listen).mockResolvedValueOnce(vi.fn());
  vi.mocked(invoke).mockReset()
    .mockResolvedValueOnce({ enabled: true, busy: false, error: 'Waiting for connection' })
    .mockResolvedValueOnce({ enabled: true, busy: false });
  const disconnect = catalogueSync.connect();
  try {
    await vi.advanceTimersByTimeAsync(1500);
    expect(invoke).toHaveBeenCalledOnce();
    window.dispatchEvent(new Event('online'));
    await vi.advanceTimersByTimeAsync(30_000);
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke).toHaveBeenLastCalledWith('catalogue_sync_run', { automatic: true });
  } finally {
    disconnect();
    vi.useRealTimers();
  }
});
