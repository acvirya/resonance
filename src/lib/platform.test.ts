import { invoke, isTauri } from '@tauri-apps/api/core';
import { getVersion } from '@tauri-apps/api/app';
import { beforeEach, expect, it, vi } from 'vitest';
import { version as browserVersion } from '../../package.json';
import { detectAppVersion, detectUiPlatform } from './platform';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn() }));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: vi.fn() }));

beforeEach(() => vi.resetAllMocks());

it('reports the installed release candidate version inside Tauri', async () => {
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(getVersion).mockResolvedValue('0.1.2-rc.3');
  expect(await detectAppVersion()).toBe('0.1.2-rc.3');
});

it('uses the frontend version in a browser without native IPC', async () => {
  vi.mocked(isTauri).mockReturnValue(false);
  expect(await detectAppVersion()).toBe(browserVersion);
  expect(getVersion).not.toHaveBeenCalled();
});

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
