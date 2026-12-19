import { invoke, isTauri } from '@tauri-apps/api/core';
import { getVersion } from '@tauri-apps/api/app';
import { getContext, setContext } from 'svelte';
import { version as browserVersion } from '../../package.json';

type UiPlatform = 'desktop' | 'mobile' | 'web';
const platformContext = Symbol('UI platform');

export async function detectAppVersion(): Promise<string> {
  return isTauri() ? getVersion() : browserVersion;
}

export async function detectUiPlatform(): Promise<UiPlatform> {
  if (!isTauri()) return 'web';
  switch (await invoke<string>('app_platform')) {
    case 'android':
    case 'ios':
      return 'mobile';
    case 'windows':
    case 'linux':
    case 'macos':
      return 'desktop';
    default:
      return 'web';
  }
}

export function setUiPlatform(platform: UiPlatform): void {
  setContext(platformContext, platform);
}

export function getUiPlatform(): UiPlatform {
  return getContext<UiPlatform | undefined>(platformContext) ?? 'web';
}
