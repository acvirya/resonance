import { invoke } from '@tauri-apps/api/core';
import { connectivity } from './connectivity.svelte';
import type { Track } from '$lib/types/music';
import { AppendResults } from '$lib/services/append-results.svelte';

interface TrackSearchPage {
  tracks: Track[];
  nextOffset: number | null;
}

export class OnlineStore extends AppendResults<Track, number> {
  query = $state('');
  private enrichment: Track[] = [];
  private workers = 0;
  private enrichmentController = new AbortController();

  replaceTrack(track: Track): void {
    this.results = this.results.map((item) =>
      item.id === track.id && item.youtubeId === track.youtubeId ? track : item,
    );
  }

  protected appended(items: Track[]): void {
    this.enrichment.push(...items.filter((track) => track.youtubeId && !track.musicMetadata));
    while (this.workers < 3 && this.enrichment.length) void this.enrich();
  }

  private async enrich(): Promise<void> {
    this.workers++;
    try {
      while (this.enrichment.length) {
        const track = this.enrichment.shift()!;
        const generation = this.generation;
        try {
          const updated = await connectivity.automatic(
            () => invoke<Track>('online_metadata', { youtubeId: track.youtubeId }),
            () => generation === this.generation && this.results.includes(track),
            this.enrichmentController.signal,
          );
          if (
            generation === this.generation &&
            this.results.includes(track) &&
            updated?.id === track.id &&
            updated.youtubeId === track.youtubeId
          )
            this.replaceTrack(updated);
        } catch {
          // The original result stays playable if metadata lookup fails.
        }
      }
    } finally {
      this.workers--;
    }
  }

  search(query: string): Promise<void> {
    query = query.trim();
    this.query = query;
    this.enrichmentController.abort();
    this.enrichmentController = new AbortController();
    this.enrichment = [];
    if (!query) return this.start();
    return this.start(async (offset) => {
      const page = await invoke<TrackSearchPage>('search_online', {
        query,
        ...(offset ? { offset } : {}),
      });
      return {
        items: page.tracks,
        next: page.nextOffset !== null && page.nextOffset > (offset ?? 0) ? page.nextOffset : null,
      };
    });
  }
}

export const online = new OnlineStore();
