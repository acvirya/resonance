import type { Track } from '$lib/types/music';
import { TrackQueryClient } from '$lib/services/track-query-client';
import type { SortField, SortOrder } from '$lib/services/track-query';

export class TrackQueryStore {
  tracks = $state.raw<Track[]>([]);
  busy = $state(false);
  error = $state('');
  private client: TrackQueryClient | null = null;
  private pending: [Track[], string, SortField, SortOrder] | null = null;
  private failure = '';
  connect(): () => void {
    try {
      this.client = new TrackQueryClient(
        new Worker(new URL('../workers/track-query.worker.ts', import.meta.url), {
          type: 'module',
        }),
        (tracks) => {
          this.tracks = tracks;
          this.busy = false;
        },
        (error) => {
          this.failure = error;
          this.error = error;
          this.busy = false;
          this.client?.dispose();
          this.client = null;
        },
      );
      if (this.pending) this.update(...this.pending);
    } catch {
      this.error = 'Pencarian koleksi tidak tersedia. Muat ulang halaman untuk mencoba kembali.';
      this.failure = this.error;
      this.busy = false;
    }
    return () => {
      this.client?.dispose();
      this.client = null;
    };
  }
  update(
    tracks: Track[],
    query: string,
    field: SortField = 'title',
    order: SortOrder = 'asc',
  ): void {
    if (this.failure) return;
    if (tracks !== this.pending?.[0]) this.tracks = [];
    this.pending = [tracks, query, field, order];
    this.busy = true;
    this.error = '';
    this.client?.query(tracks, query, field, order);
  }
}
