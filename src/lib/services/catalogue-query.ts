import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';

export type SortField = 'added' | 'title' | 'artist' | 'album' | 'duration';
export type SortOrder = 'asc' | 'desc';
export type CatalogueScope = 'all' | 'library' | 'favorites' | 'recent';

export const cataloguePageSize = 200;

export interface CatalogueQuery {
  scope?: CatalogueScope;
  playlistId?: string;
  search?: string;
  sort?: SortField;
  descending?: boolean;
  titleLanguage?: string;
  titleFallbackLanguage?: string;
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

export async function lookupAvailableAudio(sources: Iterable<string>): Promise<Set<string>> {
  const ids = [...new Set(sources)];
  const available = new Set<string>();
  for (let offset = 0; offset < ids.length; offset += cataloguePageSize) {
    const batch = ids.slice(offset, offset + cataloguePageSize);
    const matches = await invoke<string[]>('available_audio_ids', { ids: batch });
    for (const id of matches) available.add(id);
  }
  return available;
}

export function nextCollectionSort(sort: SortField, order: SortOrder, column: SortField) {
  const descending = sort === column ? order === 'asc' : column === 'added';
  return { sortField: column, sortOrder: descending ? 'desc' : 'asc' } as const;
}
