import { invoke, isTauri } from '@tauri-apps/api/core';
import { getContext, setContext } from 'svelte';

type UiPlatform = 'desktop' | 'mobile' | 'web';
const platformContext = Symbol('UI platform');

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
