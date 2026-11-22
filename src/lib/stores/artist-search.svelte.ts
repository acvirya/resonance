import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import { connectivity } from './connectivity.svelte';

export type ArtistSource = 'youtubeMusic' | 'youtube';
export const artistSearchModes = ['youtube', 'newpipe', 'youtubeMusic'] as const;
export type ArtistSearchMode = (typeof artistSearchModes)[number];

export interface OnlineArtist {
  id: string;
  name: string;
  avatarUrl: string | null;
  source: ArtistSource;
}

export interface ArtistTracks {
  name: string;
  source: ArtistSource;
  tracks: Track[];
  nextOffset: number | null;
  previousOffset: number | null;
  searchMode?: ArtistSearchMode;
}

export class ArtistSearch {
  query = $state('');
  results = $state.raw<OnlineArtist[]>([]);
  loading = $state(false);
  error = $state('');
  private revision = 0;

  async search(query: string): Promise<void> {
    const revision = ++this.revision;
    query = query.trim();
    this.query = query;
    this.results = [];
    this.loading = !!query;
    this.error = '';
    if (!query) return;
    try {
      const artists = await invoke<OnlineArtist[]>('search_online_artists', { query });
      if (revision !== this.revision) return;
      connectivity.succeeded();
      this.results = artists;
    } catch (error) {
      if (revision !== this.revision) return;
      connectivity.failed(error);
      this.error = String(error);
    } finally {
      if (revision === this.revision) this.loading = false;
    }
  }
}

export const artistSearch = new ArtistSearch();
