import type { Track } from '$lib/types/music';
import type { QueryRequest, QueryResponse, SortField, SortOrder } from './track-query';

export interface QueryWorker {
  onmessage: ((event: MessageEvent<QueryResponse>) => void) | null;
  onerror: ((event: ErrorEvent) => void) | null;
  postMessage(message: QueryRequest): void;
  terminate(): void;
}

/** Only the latest request can update the UI. Dataset is sent once per immutable snapshot. */
export class TrackQueryClient {
  private revision = 0;
  private tracks: Track[] | null = null;
  private disposed = false;
  constructor(
    private worker: QueryWorker,
    private result: (tracks: Track[]) => void,
    private error: (message: string) => void,
  ) {
    worker.onmessage = ({ data }) => {
      if (this.disposed || data.id !== this.revision || !this.tracks) return;
      this.result(Array.from(data.indices, (i) => this.tracks![i]));
    };
    worker.onerror = () => {
      if (!this.disposed)
        this.error('Pencarian koleksi gagal. Muat ulang halaman untuk mencoba kembali.');
    };
  }
  query(tracks: Track[], query: string, field: SortField, order: SortOrder): void {
    if (this.disposed) return;
    const message: QueryRequest = { id: ++this.revision, query, field, order };
    if (tracks !== this.tracks) {
      // Covers and other large fields never cross the worker boundary.
      message.tracks = tracks.map(({ id, title, artist, album, duration, dateAdded }) => ({
        id,
        title,
        artist,
        album,
        duration,
        dateAdded,
      }));
      this.tracks = tracks;
    }
    try {
      this.worker.postMessage(message);
    } catch {
      this.error('Koleksi tidak dapat diproses. Muat ulang halaman untuk mencoba kembali.');
    }
  }
  dispose(): void {
    this.disposed = true;
    this.tracks = null;
    this.worker.onmessage = null;
    this.worker.onerror = null;
    this.worker.terminate();
  }
}
