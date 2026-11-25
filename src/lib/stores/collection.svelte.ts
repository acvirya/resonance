import type { Track } from '$lib/types/music';
import {
  cataloguePageSize,
  queryCatalogue,
  type CatalogueQuery,
} from '$lib/services/catalogue-query';
import { RangeLoader } from '$lib/services/range-loader.svelte';
import { library } from './library.svelte';

export type CollectionScope = 'library' | 'favorites' | 'downloaded';
export const trackRowHeight = 64;

export class CollectionStore extends RangeLoader<Track> {
  constructor() {
    super(cataloguePageSize, 8, (tracks) => tracks.forEach((track) => library.remember(track)));
  }

  configure(query: CatalogueQuery, initial?: number): void {
    this.reset(async (offset) => {
      const result = await queryCatalogue({ ...query, offset, limit: cataloguePageSize });
      return { items: result.tracks, total: result.total };
    }, initial);
  }
}
