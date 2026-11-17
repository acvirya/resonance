import { sourceFailure } from '$lib/services/source-failure';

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
  connect(): () => void {
    const update = () => {
      this.online = navigator.onLine !== false;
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
