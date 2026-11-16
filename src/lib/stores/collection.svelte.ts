import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import type { SortField, SortOrder } from '$lib/services/track-query';
import { library } from './library.svelte';
export class CollectionStore {
  tracks = $state.raw<Track[]>([]);
  total = $state(0);
  queryKey = $state('');
  offset = $state(0);
  busy = $state(false);
  error = $state('');
  readonly pageSize = 200;
  private revision = 0;
  async load(
    scope: string,
    search: string,
    sort: SortField,
    order: SortOrder,
    offset = 0,
    offlineOnly = false,
  ): Promise<void> {
    const revision = ++this.revision;
    this.busy = true;
    this.error = '';
    try {
      const page = await invoke<{ tracks: Track[]; total: number; offset: number }>(
        'library_query',
        {
          query: {
            scope: scope === 'downloaded' ? 'library' : scope,
            search,
            sort,
            descending: order === 'desc',
            offset,
            limit: this.pageSize,
            offlineOnly: offlineOnly || scope === 'downloaded',
          },
        },
      );
      if (revision !== this.revision || !page) return;
      if (offset > 0 && offset >= page.total) {
        await this.load(
          scope,
          search,
          sort,
          order,
          Math.max(0, Math.floor((page.total - 1) / this.pageSize) * this.pageSize),
          offlineOnly,
        );
        return;
      }
      this.queryKey = JSON.stringify([scope, search, sort, order, page.offset, offlineOnly]);
      this.tracks = page.tracks;
      this.total = page.total;
      this.offset = page.offset;
      for (const track of this.tracks) library.remember(track);
      if (scope === 'library') library.tracks = this.tracks;
      if (scope === 'favorites') library.favoriteTracks = this.tracks;
    } catch (e) {
      if (revision === this.revision) this.error = String(e);
    } finally {
      if (revision === this.revision) this.busy = false;
    }
  }
  cancel(): void {
    this.revision++;
  }
}
