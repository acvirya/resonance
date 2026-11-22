import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import { isBilibiliLink } from '$lib/services/tracks';
import { connectivity } from './connectivity.svelte';

interface TrackSearchPage {
  tracks: Track[];
  nextOffset: number | null;
  previousOffset: number | null;
}

export class OnlineStore {
  results = $state.raw<Track[]>([]);
  loading = $state(false);
  error = $state('');
  searched = $state(false);
  resultVersion = $state(0);
  query = $state('');
  offset = $state(0);
  nextOffset = $state<number | null>(null);
  previousOffset = $state<number | null>(null);
  private revision = 0;
  private firstSeenOffsets = new Map<string, number>();
  replaceTrack(track: Track): void {
    this.results = this.results.map((item) =>
      item.id === track.id && item.youtubeId === track.youtubeId ? { ...item, ...track } : item,
    );
  }
  private async enrich(results: Track[], revision: number): Promise<void> {
    const pending = results.filter((t) => t.youtubeId && !t.musicMetadata);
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
  async search(query: string, offset = 0): Promise<void> {
    const revision = ++this.revision;
    query = query.trim();
    const bilibili = isBilibiliLink(query);
    if (query !== this.query) this.firstSeenOffsets.clear();
    this.query = query;
    this.offset = offset;
    this.nextOffset = null;
    this.previousOffset = null;
    this.results = [];
    if (!this.query) {
      this.error = '';
      this.loading = false;
      this.searched = false;
      return;
    }
    this.loading = true;
    this.error = '';
    this.searched = true;
    try {
      const page = await invoke<TrackSearchPage>('search_online', {
        query,
        ...(offset ? { offset } : {}),
      });
      if (revision === this.revision) {
        if (!bilibili) connectivity.succeeded();
        const results = page.tracks.filter((track) => {
          const earlier = this.firstSeenOffsets.get(track.id);
          if (earlier !== undefined && earlier < offset) return false;
          this.firstSeenOffsets.set(track.id, offset);
          return true;
        });
        this.resultVersion = revision;
        this.results = results;
        this.nextOffset = page.nextOffset;
        this.previousOffset = page.previousOffset;
        void this.enrich(results, revision);
      }
    } catch (e) {
      if (revision === this.revision) {
        if (!bilibili) connectivity.failed(e);
        this.error = String(e);
      }
    } finally {
      if (revision === this.revision) this.loading = false;
    }
  }
}
export const online = new OnlineStore();
