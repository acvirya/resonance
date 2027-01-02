import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { refreshCatalogue } from '$lib/services/catalogue';
import { undo } from '$lib/stores/undo.svelte';
import { recordError } from '$lib/services/error-log';
import { subscribeWithRetry } from '$lib/services/subscribe-with-retry';

type Clock = Record<string, number>;

export interface SyncStatus {
  available: boolean;
  device: string;
  connected: boolean;
  enabled: boolean;
  consentRequired: boolean;
  busy: boolean;
  error: string | null;
  blocked: string | null;
  lastSync: number | null;
  pending: number;
  waiting: number;
  progress: Clock;
  peers: { device: string; progress: Clock; matches: boolean | null; at: number }[];
}

export interface Counts {
  tracks: number;
  favorites: number;
  playlists: number;
  edits: number;
}

export interface MergePreview {
  local: Counts;
  remote: Counts;
  reconnect: boolean;
  rebuild: boolean;
}

export interface Conflict {
  key: { kind: string; entity: string; item: string };
  field: string;
  title: string;
  choices: unknown[];
}

class CatalogueSync {
  status = $state<SyncStatus>();
  running = $state(false);
  #run: Promise<void> | undefined;
  #statusRequest = 0;

  async refresh() {
    // The run's caller receives its failure. The settings read still needs the
    // native status, including any recovery or consent state left by that run.
    if (this.#run) await this.#run.catch(() => {});
    const request = ++this.#statusRequest;
    const status = await invoke<SyncStatus>('catalogue_sync_status');
    if (request === this.#statusRequest) this.status = status;
  }

  run(manual = false): Promise<void> {
    if (this.#run) return this.#run;
    if (!manual && !navigator.onLine) return Promise.resolve();
    if (!manual && this.status && !this.status.busy) {
      if (!this.status.enabled || this.status.consentRequired || this.status.blocked) return Promise.resolve();
      const age = Date.now() - (this.status.lastSync ?? 0);
      if (!this.status.error && age >= 0 && age < 86_400_000) return Promise.resolve();
    }
    this.#statusRequest++;
    this.running = true;
    this.#run = invoke<SyncStatus>('catalogue_sync_run', { automatic: !manual })
      .then((status) => { this.status = status; })
      .finally(() => {
        this.#run = undefined;
        this.running = false;
      });
    return this.#run;
  }

  connect(automatic = true) {
    if (!isTauri()) return () => {};
    let disposed = false;
    let refresh: Promise<void> = Promise.resolve();
    const report = (error: unknown) => recordError('Catalogue sync', error);
    const onUpdate = () => {
      refresh = refresh.then(async () => {
        if (disposed) return;
        const refreshDownloads = async () => {
          await refreshCatalogue().catch(report);
          if (disposed) return;
          const { downloads } = await import('$lib/downloads/downloads.svelte');
          await downloads.refreshAutomaticMembership();
        };
        await Promise.all([refreshDownloads().catch(report), undo.refresh().catch(report)]);
      }).catch(report);
    };
    let listening = false;
    let initial: ReturnType<typeof setTimeout> | undefined;
    let retry: ReturnType<typeof setTimeout> | undefined;
    const wake = () => {
      if (!automatic || !listening || disposed || !navigator.onLine) return;
      clearTimeout(retry);
      void this.run().then(() => {
        clearTimeout(retry);
        if (!disposed && navigator.onLine && this.status?.error === 'Waiting for connection') {
          retry = setTimeout(wake, 30_000);
        }
      }).catch(report);
    };
    const stop = subscribeWithRetry(() => listen('catalogue-sync-updated', onUpdate), {
      onError: report,
      onReady: () => {
        initial = setTimeout(() => {
          listening = true;
          wake();
        }, 1500);
      },
    });
    const online = () => {
      wake();
    };
    const timer = window.setInterval(wake, 900_000);
    window.addEventListener('online', online);
    window.addEventListener('focus', wake);
    document.addEventListener('visibilitychange', wake);
    return () => {
      disposed = true;
      clearTimeout(initial);
      clearTimeout(retry);
      clearInterval(timer);
      window.removeEventListener('online', online);
      window.removeEventListener('focus', wake);
      document.removeEventListener('visibilitychange', wake);
      stop();
    };
  }
}

export const catalogueSync = new CatalogueSync();
