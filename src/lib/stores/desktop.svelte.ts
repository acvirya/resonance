import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { queue } from '$lib/playback/queue.svelte';
import { coalescedRefresh } from '$lib/services/coalesced-refresh';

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
      await queue.stop();
      break;
  }
}
export const desktop = new (class {
  mini = $state(false);
  maximized = $state(false);
  error = $state('');
  private syncWindow = coalescedRefresh(
    () => getCurrentWindow().isMaximized(),
    (maximized) => { this.maximized = maximized; },
  );
  async windowAction(action: 'minimize' | 'toggleMaximize' | 'close'): Promise<void> {
    if (!isTauri()) return;
    try {
      await getCurrentWindow()[action]();
      if (action === 'toggleMaximize') await this.syncWindow.refresh();
    } catch (e) {
      this.error = String(e);
    }
  }
  private modeRevision = 0;
  private pendingMode: Promise<void> | null = null;
  toggleMini(): Promise<void> {
    if (!isTauri()) {
      this.mini = !this.mini;
      return Promise.resolve();
    }
    return (this.pendingMode ??= invoke<boolean>('toggle_mini_player')
      .then((mini) => {
        this.modeRevision++;
        this.mini = mini;
      })
      .catch((error) => { this.error = String(error); })
      .finally(() => { this.pendingMode = null; }));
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
          void this.syncWindow.refresh().catch((e) => {
            this.error = String(e);
          });
        }),
      );
      await this.syncWindow.refresh();
      const revision = this.modeRevision;
      const status = await invoke<{ mini: boolean; shortcutErrors: string[] }>('desktop_status');
      if (revision === this.modeRevision) this.mini = status.mini;
      this.error = status.shortcutErrors.join('\n');
    } catch (e) {
      this.error = String(e);
    }
    return () => stops.forEach((stop) => stop());
  }
})();
