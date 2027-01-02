import { invoke, isTauri } from '@tauri-apps/api/core';
import { clientNetworkFailure, sourceFailure } from '$lib/services/source-failure';

export class ConnectivityStore {
  online = $state(typeof navigator === 'undefined' || navigator.onLine !== false);
  source = $state<'unknown' | 'reachable' | 'unreachable'>('unknown');
  private listeners = new Set<() => void>();
  /** Only real source requests are evidence; a cached/local success says nothing about YouTube. */
  succeeded(): void {
    this.source = 'reachable';
  }
  failed(error: unknown): void {
    if (sourceFailure(error).code === 'network') this.source = 'unreachable';
  }
  subscribe(listener: () => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }
  /** Retry only background reads, after the preceding IPC call has released its slot. */
  async automatic<T>(request: () => Promise<T>, current: () => boolean, signal?: AbortSignal): Promise<T> {
    while (current()) {
      if (this.online) {
        try {
          return await request();
        } catch (error) {
          if (!clientNetworkFailure(error)) throw error;
        }
      }
      await this.waitForRecovery(signal);
    }
    throw new Error('Background request superseded');
  }

  async waitUntilOnline(signal: AbortSignal): Promise<void> {
    do {
      await this.waitForRecovery(signal);
    } while (!this.online);
  }

  private async waitForRecovery(signal?: AbortSignal): Promise<void> {
    signal?.throwIfAborted();
    await new Promise<void>((resolve) => {
      const finish = () => {
        clearTimeout(timer);
        unsubscribe();
        signal?.removeEventListener('abort', finish);
        resolve();
      };
      const unsubscribe = this.subscribe(() => {
        if (this.online) finish();
      });
      // Recheck stale sessions and recover from DNS failures without an online event.
      const timer = setTimeout(finish, 30_000);
      signal?.addEventListener('abort', finish, { once: true });
    });
    signal?.throwIfAborted();
  }

  connect(): () => void {
    const update = () => {
      this.online = navigator.onLine !== false;
      if (isTauri()) void invoke('set_network_online', { online: this.online }).catch(() => {});
      this.source = 'unknown';
      for (const listener of this.listeners) listener();
    };
    update();
    window.addEventListener('online', update);
    window.addEventListener('offline', update);
    return () => {
      window.removeEventListener('online', update);
      window.removeEventListener('offline', update);
    };
  }
}
export const connectivity = new ConnectivityStore();
