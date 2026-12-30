import { expect, it, vi } from 'vitest';
vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: () => true }));
const native = vi.hoisted(() => ({
  minimize: vi.fn(async () => {}),
  toggleMaximize: vi.fn(async () => {}),
  close: vi.fn(async () => {}),
  isMaximized: vi.fn(async () => true),
  onResized: vi.fn(async (_callback: () => void) => vi.fn()),
}));
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => native }));
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn(async () => vi.fn()) }));
vi.mock('$lib/playback/queue.svelte', () => ({
  queue: { togglePlay: vi.fn(), playNext: vi.fn(), playPrevious: vi.fn(), stop: vi.fn() },
}));
import { invoke } from '@tauri-apps/api/core';
import { queue } from '$lib/playback/queue.svelte';
import { desktop, handleMediaAction } from './desktop.svelte';
import { listen } from '@tauri-apps/api/event';

it('routes native tray/keyboard actions through the same queue controller', async () => {
  for (const action of ['toggle', 'next', 'previous', 'stop', 'unknown'])
    await handleMediaAction(action);
  expect(queue.togglePlay).toHaveBeenCalledTimes(1);
  expect(queue.playNext).toHaveBeenCalledTimes(1);
  expect(queue.playPrevious).toHaveBeenCalledTimes(1);
  expect(queue.stop).toHaveBeenCalledTimes(1);
});
it('commits mini mode only when the native resize succeeds', async () => {
  vi.mocked(invoke).mockRejectedValueOnce('resize failed').mockResolvedValueOnce(true);
  await desktop.toggleMini();
  expect(desktop.mini).toBe(false);
  expect(desktop.error).toContain('resize failed');
  const pending = desktop.toggleMini();
  expect(desktop.toggleMini()).toBe(pending);
  await pending;
  expect(desktop.mini).toBe(true);
});

it('uses native minimize, maximize and close requests and surfaces window failures', async () => {
  await desktop.windowAction('minimize');
  await desktop.windowAction('toggleMaximize');
  await desktop.windowAction('close');
  expect(native.minimize).toHaveBeenCalledTimes(1);
  expect(native.toggleMaximize).toHaveBeenCalledTimes(1);
  expect(native.close).toHaveBeenCalledTimes(1);
  expect(desktop.maximized).toBe(true);
  native.minimize.mockRejectedValueOnce(new Error('Window unavailable'));
  await desktop.windowAction('minimize');
  expect(desktop.error).toContain('Window unavailable');
});

it('keeps window controls active while retrying a failed media subscription', async () => {
  vi.useFakeTimers();
  vi.mocked(listen).mockRejectedValueOnce(new Error('Media unavailable'));
  vi.mocked(invoke).mockResolvedValueOnce({ mini: true, shortcutErrors: [] });
  const disconnect = await desktop.connect();
  try {
    expect(desktop.mini).toBe(true);
    expect(desktop.error).toContain('Media unavailable');
    expect(native.onResized).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(1000);
    expect(listen).toHaveBeenCalledTimes(2);
  } finally {
    disconnect();
    vi.useRealTimers();
  }
});

it('synchronizes OS resize state and releases native listeners on disconnect', async () => {
  vi.mocked(invoke).mockResolvedValueOnce({ mini: false, shortcutErrors: [] });
  const disconnect = await desktop.connect();
  await vi.waitFor(() => expect(desktop.maximized).toBe(true));
  native.isMaximized.mockResolvedValueOnce(false);
  native.onResized.mock.calls.at(-1)![0]();
  await vi.waitFor(() => expect(desktop.maximized).toBe(false));
  disconnect();
  expect(await native.onResized.mock.results.at(-1)!.value).toHaveBeenCalledTimes(1);
  expect(await vi.mocked(listen).mock.results.at(-1)!.value).toHaveBeenCalledTimes(1);
});
