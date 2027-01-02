import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import { AppendResults } from '$lib/services/append-results.svelte';

export type ArtistSource = 'youtubeMusic' | 'youtube';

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
}

interface ArtistCursor {
  musicOffset: number | null;
  channelsOffset: number | null;
}

interface ArtistPage {
  artists: OnlineArtist[];
  next: ArtistCursor | null;
}

export class ArtistSearch extends AppendResults<OnlineArtist, ArtistCursor> {
  query = $state('');

  search(query: string): Promise<void> {
    query = query.trim();
    this.query = query;
    if (!query) return this.start();
    return this.start(async (cursor) => {
      const page = await invoke<ArtistPage>('search_online_artists', {
        query,
        ...(cursor ? { cursor } : {}),
      });
      return { items: page.artists, next: page.next };
    });
  }
}

interface ArtistTrackCursor {
  offset: number;
  source: ArtistSource;
}

class ArtistCatalogue extends AppendResults<Track, ArtistTrackCursor, string> {
  constructor(
    private readonly id: string,
    private readonly source: ArtistSource,
  ) {
    super();
  }

  search(): Promise<void> {
    return this.start(async (cursor) => {
      const source = cursor?.source ?? this.source;
      const offset = cursor?.offset ?? 0;
      const result = await invoke<ArtistTracks>('online_artist_tracks', {
        channelId: this.id,
        offset,
        source,
      });
      return {
        items: result.tracks,
        next:
          result.nextOffset === null || result.nextOffset <= offset
            ? null
            : {
                offset: result.nextOffset,
                source: result.source,
              },
        metadata: result.name,
      };
    });
  }
}

const catalogues = new Map<string, ArtistCatalogue>();

export function cachedArtistCatalogues(): ArtistCatalogue[] {
  return [...catalogues.values()];
}

export function artistCatalogue(id: string, source: ArtistSource): ArtistCatalogue {
  const key = JSON.stringify([id, source]);
  const existing = catalogues.get(key);
  if (existing) {
    catalogues.delete(key);
    catalogues.set(key, existing);
    return existing;
  }
  const catalogue = new ArtistCatalogue(id, source);
  catalogues.set(key, catalogue);
  if (catalogues.size > 6) catalogues.delete(catalogues.keys().next().value!);
  return catalogue;
}

export const artistSearch = new ArtistSearch();
