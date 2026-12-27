import { invoke } from '@tauri-apps/api/core';
import { SvelteMap } from 'svelte/reactivity';
import type { Track } from '$lib/types/music';
import { lookupCatalogue } from '$lib/services/catalogue-query';
import { toasts } from './toasts.svelte';
import { undo } from './undo.svelte';
import type { DownloadStore } from '$lib/downloads/downloads.svelte';

export type TrackBatchAction =
  'add' | 'remove' | 'delete-download' | 'playlist-add' | 'playlist-remove' | 'download';

export interface TrackBatchResult {
  changeId: string;
  tracks: Track[];
}

// Match the native track_batch limit before any download jobs are cancelled.
const maxBatchTracks = 10_000;

/** A bounded view of the native catalogue. SQLite owns membership and metadata. */
export class LibraryStore {
  recentTracks = $state.raw<Track[]>([]);
  ready = $state(false);
  revision = $state(0);
  pendingRemoval = $state<Track | null>(null);
  private known = new SvelteMap<string, Track>();
  private membershipListeners = new Set<(tracks: Track[]) => void>();
  private tail: Promise<unknown> = Promise.resolve();
  constructor(private readonly downloadStore?: Pick<DownloadStore, 'withCancelledSources'>) {}
  batch(
    tracks: Track[],
    action: TrackBatchAction,
    playlistId?: string,
    newPlaylistName?: string,
  ): Promise<TrackBatchResult> {
    if (tracks.length > maxBatchTracks)
      return Promise.reject(new Error('Select up to 10,000 tracks per catalogue action.'));
    const result = this.tail
      .catch(() => {})
      .then(async () => {
        const mutate = async () => {
          const saved = await invoke<TrackBatchResult>('track_batch', {
            tracks,
            action,
            playlistId,
            newPlaylistName,
          });
          this.applyTracks(saved.tracks);
          if (['add', 'remove', 'playlist-add'].includes(action))
            this.publishMembership(saved.tracks);
          return saved;
        };
        if (action !== 'remove' && action !== 'delete-download') return mutate();
        const downloads = this.downloadStore ?? (await import('$lib/downloads/downloads.svelte')).downloads;
        return downloads.withCancelledSources(tracks, mutate);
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
    this.applyTracks([track]);
  }
  subscribeMembership(callback: (tracks: Track[]) => void): () => void {
    this.membershipListeners.add(callback);
    return () => this.membershipListeners.delete(callback);
  }
  private publishMembership(tracks: Track[]): void {
    for (const callback of this.membershipListeners) callback(tracks);
  }
  private applyTracks(tracks: Track[]): void {
    if (!tracks.length) return;
    const byId = new Map(tracks.map((track) => [track.id, track]));
    for (const track of byId.values()) this.remember(track);
    this.recentTracks = this.recentTracks.map((track) => byId.get(track.id) ?? track);
    this.revision++;
  }
  rememberedTracks(): Track[] {
    return [...this.known.values()];
  }
  isInLibrary(track: Track): boolean {
    return (this.known.get(track.id) ?? track).inLibrary === true;
  }
  snapshot(track: Track): Track {
    return this.known.get(track.id) ?? track;
  }
  isFavorite(track: Track): boolean {
    return this.snapshot(track).isFavorite === true;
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
    if (updated) {
      this.applyTrack(updated);
      if (action === 'add' || action === 'favorite') this.publishMembership([updated]);
    }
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
      await this.batch([track], 'remove');
    } catch (e) {
      toasts.show(e);
      return false;
    }
    try {
      const { playlists } = await import('./playlists.svelte');
      await playlists.refreshAfterRemoval(track);
    } catch (error) {
      toasts.show(`Track removed, but playlists could not be refreshed: ${String(error)}`);
    }
    await undo.refresh();
    return true;
  }
  async deleteDownload(track: Track): Promise<void> {
    try {
      await this.batch([track], 'delete-download');
      await undo.refresh();
    } catch (error) {
      toasts.show(error);
    }
  }
  toggleFavorite(track: Track): void {
    void this.action(track, 'favorite').catch((e) => toasts.show(e));
  }
  recordPlay(track: Track): void {
    this.recentTracks = [track, ...this.recentTracks.filter((t) => t.id !== track.id)].slice(
      0,
      100,
    );
    void this.action(track, 'recent').catch((e) => toasts.show(e));
  }
  replaceTrack(track: Track): Track {
    const previous = this.known.get(track.id);
    const downloaded = previous?.downloaded ?? track.downloaded;
    const updated = {
      ...track,
      inLibrary: previous?.inLibrary ?? track.inLibrary,
      isFavorite: previous?.isFavorite ?? track.isFavorite,
      downloaded,
      filePath: downloaded === false ? undefined : previous?.filePath ?? track.filePath,
    };
    this.applyTrack(updated);
    return updated;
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
