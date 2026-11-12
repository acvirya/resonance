import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';

export class OnlineStore {
  results = $state.raw<Track[]>([]);
  loading = $state(false);
  error = $state('');
  searched = $state(false);
  resultVersion = $state(0);
  private revision = 0;
  replaceTrack(track: Track): void {
    this.results = this.results.map((item) =>
      item.id === track.id && item.youtubeId === track.youtubeId ? { ...item, ...track } : item,
    );
  }
  private async enrich(results: Track[], revision: number): Promise<void> {
    const pending = results.filter(
      (t) => t.youtubeId && (!t.artist || !t.album || !t.coverUrl || !t.duration),
    );
    let index = 0;
    await Promise.all(
      Array.from({ length: Math.min(3, pending.length) }, async () => {
        while (revision === this.revision && index < pending.length) {
          const track = pending[index++];
          try {
            const updated = await invoke<Track>('online_metadata', { youtubeId: track.youtubeId });
            if (
              revision === this.revision &&
              updated?.id === track.id &&
              updated.youtubeId === track.youtubeId
            )
              this.replaceTrack(updated);
          } catch {
            /* A failed metadata lookup leaves the playable search snapshot intact. */
          }
        }
      }),
    );
  }
  async search(query: string): Promise<void> {
    const revision = ++this.revision;
    if (!query.trim()) {
      this.results = [];
      this.error = '';
      this.loading = false;
      this.searched = false;
      return;
    }
    this.loading = true;
    this.error = '';
    this.searched = true;
    try {
      const results = await invoke<Track[]>('search_online', { query: query.trim() });
      if (revision === this.revision) {
        this.resultVersion = revision;
        this.results = results;
        void this.enrich(results, revision);
      }
    } catch (e) {
      if (revision === this.revision) {
        this.error = String(e);
        this.results = [];
      }
    } finally {
      if (revision === this.revision) this.loading = false;
    }
  }
}
export const online = new OnlineStore();
