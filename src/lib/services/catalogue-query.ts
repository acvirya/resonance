import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';

export type SortField = 'title' | 'artist' | 'album' | 'duration';
export type SortOrder = 'asc' | 'desc';
export type CatalogueScope = 'library' | 'favorites' | 'recent';

export const cataloguePageSize = 200;

interface CatalogueQuery {
  scope?: CatalogueScope;
  playlistId?: string;
  search?: string;
  sort?: SortField;
  descending?: boolean;
  offset?: number;
  limit?: number;
  offlineOnly?: boolean;
}

interface CataloguePage {
  tracks: Track[];
  total: number;
  offset: number;
}

export function queryCatalogue(query: CatalogueQuery): Promise<CataloguePage> {
  return invoke('library_query', { query });
}

export function lookupCatalogue(ids: string[]): Promise<Track[]> {
  return invoke('library_tracks', { ids });
}
