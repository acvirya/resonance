import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { queue } from '$lib/playback/queue.svelte';
import { coalescedRefresh } from '$lib/services/coalesced-refresh';
import { subscribeWithRetry } from '$lib/services/subscribe-with-retry';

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
    this.error = '';
    const onError = (error: unknown) => {
      this.error = String(error);
    };
    const refresh = () => void this.syncWindow.refresh().catch(onError);
    const stopMedia = subscribeWithRetry(
      () =>
        listen<string>('media-control', ({ payload }) => {
          void handleMediaAction(payload).catch(onError);
        }),
      { onError },
    );
    const stopResize = subscribeWithRetry(() => getCurrentWindow().onResized(refresh), {
      onReady: refresh,
      onError,
    });
    const revision = this.modeRevision;
    try {
      const status = await invoke<{ mini: boolean; shortcutErrors: string[] }>('desktop_status');
      if (revision === this.modeRevision) this.mini = status.mini;
      if (status.shortcutErrors.length) this.error = status.shortcutErrors.join('\n');
    } catch (e) {
      onError(e);
    }
    return () => {
      stopMedia();
      stopResize();
    };
  }
})();
