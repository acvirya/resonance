import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { queue } from '$lib/playback/queue.svelte';
import { player } from '$lib/playback/player.svelte';

export async function handleMediaAction(action: string): Promise<void> {
  switch (action) {
    case 'toggle':
      await queue.togglePlay();
      break;
    case 'next':
      await queue.playNext();
      break;
    case 'previous':
      await queue.playPrevious();
      break;
    case 'stop':
      await player.stop();
      break;
  }
}
export const desktop = new (class {
  mini = $state(false);
  maximized = $state(false);
  error = $state('');
  private async syncWindow(): Promise<void> {
    this.maximized = await getCurrentWindow().isMaximized();
  }
  async windowAction(action: 'minimize' | 'toggleMaximize' | 'close'): Promise<void> {
    if (!isTauri()) return;
    try {
      await getCurrentWindow()[action]();
      if (action === 'toggleMaximize') await this.syncWindow();
    } catch (e) {
      this.error = String(e);
    }
  }
  async toggleMini(): Promise<void> {
    try {
      if (isTauri()) await invoke('set_mini_player', { enabled: !this.mini });
      this.mini = !this.mini;
    } catch (e) {
      this.error = String(e);
    }
  }
  async connect(): Promise<() => void> {
    if (!isTauri()) return () => {};
    const stops: (() => void)[] = [];
    try {
      stops.push(
        await listen<string>('media-control', ({ payload }) => {
          void handleMediaAction(payload).catch((e) => {
            this.error = String(e);
          });
        }),
      );
      stops.push(
        await getCurrentWindow().onResized(() => {
          void this.syncWindow().catch((e) => {
            this.error = String(e);
          });
        }),
      );
      await this.syncWindow();
      const errors = await invoke<string[]>('desktop_status');
      this.error = errors.join('\n');
    } catch (e) {
      this.error = String(e);
    }
    return () => stops.forEach((stop) => stop());
  }
})();
