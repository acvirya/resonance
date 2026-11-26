import { invoke, isTauri } from '@tauri-apps/api/core';
import { beforeEach, expect, it, vi } from 'vitest';
import { detectUiPlatform } from './platform';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn() }));

beforeEach(() => vi.resetAllMocks());

it('runs the responsive web layout without calling native IPC in a browser', async () => {
  vi.mocked(isTauri).mockReturnValue(false);
  expect(await detectUiPlatform()).toBe('web');
  expect(invoke).not.toHaveBeenCalled();
});

it.each([
  ['android', 'mobile'],
  ['ios', 'mobile'],
  ['windows', 'desktop'],
  ['linux', 'desktop'],
  ['macos', 'desktop'],
  ['unknown', 'web'],
])('selects the %s UI from native platform information', async (os, expected) => {
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(invoke).mockResolvedValue(os);
  expect(await detectUiPlatform()).toBe(expected);
  expect(invoke).toHaveBeenCalledExactlyOnceWith('app_platform');
});
