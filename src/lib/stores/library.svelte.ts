import { invoke } from '@tauri-apps/api/core';
import { SvelteMap } from 'svelte/reactivity';
import type { Track } from '$lib/types/music';
import { lookupCatalogue } from '$lib/services/catalogue-query';
import { toasts } from './toasts.svelte';
import { undo } from './undo.svelte';
import type { DownloadStore } from './downloads.svelte';

/** A bounded view of the native catalogue. SQLite owns membership and metadata. */
export class LibraryStore {
  recentTracks = $state.raw<Track[]>([]);
  ready = $state(false);
  revision = $state(0);
  pendingRemoval = $state<Track | null>(null);
  private known = new SvelteMap<string, Track>();
  private tail: Promise<unknown> = Promise.resolve();
  constructor(private readonly downloadStore?: DownloadStore) {}
  private deleteAssets(track: Track, action: 'remove' | 'delete-download'): Promise<string> {
    const result = this.tail
      .catch(() => {})
      .then(async () => {
        const downloads = this.downloadStore ?? (await import('./downloads.svelte')).downloads;
        return downloads.withCancelledSources([track], () =>
          invoke<string>('track_batch', { tracks: [track], action }),
        );
      });
    this.tail = result;
    return result;
  }
  remember(track: Track): void {
    this.known.delete(track.id);
    this.known.set(track.id, track);
    while (this.known.size > 2000) this.known.delete(this.known.keys().next().value!);
  }
  applyTrack(track: Track): void {
    this.remember(track);
    this.recentTracks = this.recentTracks.map((t) => (t.id === track.id ? track : t));
    this.revision++;
  }
  isInLibrary(track: Track): boolean {
    return (this.known.get(track.id) ?? track).inLibrary === true;
  }
  snapshot(track: Track): Track {
    return this.known.get(track.id) ?? track;
  }
  isFavorite(id: string, track?: Track): boolean {
    return (this.known.get(id) ?? track)?.isFavorite === true;
  }
  async action(
    track: Track,
    action: 'add' | 'favorite' | 'recent' | 'remember' | 'metadata',
  ): Promise<Track> {
    const result = this.tail
      .catch(() => {})
      .then(() => invoke<Track>('library_action', { track, action }));
    this.tail = result;
    const updated = await result;
    if (updated) this.applyTrack(updated);
    if (['add', 'favorite', 'metadata'].includes(action)) await undo.refresh();
    return updated ?? track;
  }
  async add(track: Track): Promise<void> {
    try {
      await this.action(track, 'add');
    } catch (e) {
      toasts.show(e);
    }
  }
  async remove(track: Track): Promise<boolean> {
    try {
      await this.deleteAssets(track, 'remove');
      this.applyTrack({
        ...this.snapshot(track),
        inLibrary: false,
        isFavorite: false,
        downloaded: false,
        filePath: undefined,
      });
      const { playlists } = await import('./playlists.svelte');
      await playlists.refreshAfterRemoval(track);
      await undo.refresh();
      return true;
    } catch (e) {
      toasts.show(e);
      return false;
    }
  }
  async deleteDownload(track: Track): Promise<void> {
    try {
      await this.deleteAssets(track, 'delete-download');
      this.applyTrack({ ...this.snapshot(track), downloaded: false, filePath: undefined });
      await undo.refresh();
    } catch (error) {
      toasts.show(error);
    }
  }
  toggleFavorite(_id: string, track?: Track): void {
    if (track) void this.action(track, 'favorite').catch((e) => toasts.show(e));
  }
  recordPlay(track: Track): void {
    this.recentTracks = [track, ...this.recentTracks.filter((t) => t.id !== track.id)].slice(
      0,
      100,
    );
    void this.action(track, 'recent').catch((e) => toasts.show(e));
  }
  replaceTrack(track: Track): void {
    const previous = this.known.get(track.id);
    this.applyTrack({
      ...track,
      inLibrary: previous?.inLibrary ?? track.inLibrary,
      isFavorite: previous?.isFavorite ?? track.isFavorite,
      downloaded: previous?.downloaded ?? track.downloaded,
      filePath: previous?.filePath ?? track.filePath,
    });
  }
  async hydrate(tracks: Track[]): Promise<Track[]> {
    const before = new Map(tracks.map((track) => [track.id, this.known.get(track.id)]));
    const ids = tracks.flatMap((track) => (track.youtubeId ? [track.youtubeId] : []));
    const saved = ids.length ? await lookupCatalogue(ids) : [];
    const byId = new Map(saved?.map((t) => [t.id, t]));
    const hydrated = new Map<string, Track>();
    for (const track of tracks) {
      const current = this.known.get(track.id);
      // A still-pending read cannot roll back a mutation published while it was in flight.
      if (current && current !== before.get(track.id)) {
        hydrated.set(track.id, current);
      } else {
        const stored = byId.get(track.id);
        if (stored) {
          hydrated.set(track.id, stored);
        } else if (saved && track.youtubeId) {
          // A successful lookup can omit rows after catalogue recovery.
          hydrated.set(track.id, {
            ...track,
            inLibrary: false,
            isFavorite: false,
            downloaded: false,
            filePath: undefined,
          });
        }
      }
    }
    for (const track of hydrated.values()) this.remember(track);
    return tracks.map((track) => {
      const updated = hydrated.get(track.id);
      return updated ? { ...track, ...updated, queueEntryId: track.queueEntryId } : track;
    });
  }
}
export const library = new LibraryStore();
