import type { Track } from '$lib/types/music';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { toasts } from './toasts.svelte';
import { readSaved, save } from '$lib/services/storage';
import { cataloguePageSize, queryCatalogue } from '$lib/services/catalogue-query';
import { undo } from './undo.svelte';
import { library } from './library.svelte';

export interface Playlist {
  id: string;
  name: string;
  tracks: Track[];
  trackCount?: number;
  totalDuration?: number;
  artwork?: Track | null;
  pinned?: boolean;
  cover?: { icon: string; color: string } | null;
}
export const playlistIcons = [
  'music',
  'heart',
  'star',
  'headphones',
  'disc',
  'moon',
  'sun',
  'flame',
] as const;
export const playlistColors = [
  '#064e3b',
  '#164e63',
  '#312e81',
  '#581c87',
  '#831843',
  '#7c2d12',
  '#713f12',
  '#27272a',
] as const;
export function isTrack(value: unknown): value is Track {
  if (!value || typeof value !== 'object') return false;
  const t = value as Track;
  return (
    typeof t.id === 'string' &&
    typeof t.title === 'string' &&
    (t.source === 'local' || t.source === 'youtube') &&
    Number.isFinite(t.duration)
  );
}
export function readStoredPlaylists(): Playlist[] {
  return readSaved(
    'playlists',
    [],
    (v): v is Playlist[] =>
      Array.isArray(v) &&
      v.every(
        (p) =>
          p &&
          typeof p.id === 'string' &&
          typeof p.name === 'string' &&
          Array.isArray(p.tracks) &&
          p.tracks.every(isTrack),
      ),
  );
}
export class PlaylistStore {
  items = $state.raw<Playlist[]>([]);
  revision = $state(0);
  restore(): void {
    this.items = readStoredPlaylists();
  }
  private tail: Promise<unknown> = Promise.resolve();
  private serialize<T>(operation: () => Promise<T>): Promise<T> {
    const result = this.tail.then(operation);
    this.tail = result.catch(() => {});
    return result;
  }
  private async readSummaries(): Promise<void> {
    this.items = (await invoke<Playlist[]>('playlist_catalogue')) ?? [];
    this.revision++;
  }
  hydrate(): Promise<void> {
    return this.serialize(() => this.readSummaries());
  }
  private commit(items: Playlist[], label?: string): void {
    save('playlists', items);
    if (label) {
      const previous = this.items;
      undo.record(label, () => {
        this.commit(previous);
      });
    }
    this.items = items;
    this.revision++;
  }
  private mutate(id: string, action: string, args: Record<string, unknown> = {}): void {
    void this.serialize(async () => {
      try {
        this.items = await invoke<Playlist[]>('playlist_mutate', { id, action, ...args });
        this.revision++;
      } catch (error) {
        toasts.show(error);
        await this.readSummaries();
        return;
      }
      await undo.refresh();
    }).catch((error) => toasts.show(error));
  }
  async refreshAfterRemoval(track: Track): Promise<void> {
    if (isTauri()) await this.hydrate();
    else
      this.commit(
        this.items.map((p) => ({ ...p, tracks: p.tracks.filter((t) => t.id !== track.id) })),
      );
  }
  async containingPlaylists(tracks: Track[]): Promise<Set<string>> {
    if (!tracks.length) return new Set();
    if (!isTauri()) {
      const selected = [...new Set(tracks.map((track) => track.id))];
      return new Set(
        this.items
          .filter((playlist) => {
            const members = new Set(playlist.tracks.map((track) => track.id));
            return selected.every((id) => members.has(id));
          })
          .map((playlist) => playlist.id),
      );
    }
    await this.tail;
    const ids = [...new Set(tracks.flatMap((track) => (track.youtubeId ? [track.youtubeId] : [])))];
    if (tracks.some((track) => !track.youtubeId)) return new Set();
    const counts = new Map<string, number>();
    for (let offset = 0; offset < ids.length; offset += cataloguePageSize) {
      const batch = ids.slice(offset, offset + cataloguePageSize);
      const memberships = await invoke<Record<string, string[]>>('playlist_memberships_many', {
        youtubeIds: batch,
      });
      for (const id of batch) {
        for (const playlist of memberships[id] ?? []) {
          counts.set(playlist, (counts.get(playlist) ?? 0) + 1);
        }
      }
    }
    return new Set([...counts].filter(([, count]) => count === ids.length).map(([id]) => id));
  }
  async allTracks(id: string): Promise<Track[]> {
    if (!isTauri()) return this.items.find((p) => p.id === id)?.tracks ?? [];
    await this.tail;
    const tracks: Track[] = [];
    for (let offset = 0; ; offset += cataloguePageSize) {
      const page = await queryCatalogue({
        playlistId: id,
        offset,
        limit: cataloguePageSize,
      });
      tracks.push(...page.tracks);
      if (tracks.length >= page.total || !page.tracks.length) break;
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
    return tracks;
  }
  async play(id: string, where?: 'next' | 'last'): Promise<void> {
    try {
      const tracks = await this.allTracks(id);
      const { queue } = await import('$lib/playback/queue.svelte');
      if (where) queue.queueMany(tracks, where);
      else queue.playAll(tracks);
    } catch (error) {
      toasts.show(error);
    }
  }
  async download(id: string): Promise<void> {
    try {
      const tracks = await this.allTracks(id);
      const { downloads } = await import('$lib/downloads/downloads.svelte');
      await downloads.startSelection(tracks);
    } catch (error) {
      toasts.show(error);
    }
  }
  create(name: string): string {
    if (!name.trim()) throw new Error('Enter a playlist name.');
    const id = crypto.randomUUID();
    if (isTauri()) {
      this.items = [
        ...this.items,
        { id, name: name.trim(), tracks: [], trackCount: 0, totalDuration: 0 },
      ];
      this.mutate(id, 'create', { name: name.trim() });
    } else this.commit([...this.items, { id, name: name.trim(), tracks: [] }], 'Create playlist');
    return id;
  }
  rename(id: string, name: string): void {
    if (!name.trim()) throw new Error('Enter a playlist name.');
    if (isTauri()) {
      this.mutate(id, 'rename', { name: name.trim() });
      return;
    }
    this.commit(
      this.items.map((p) => (p.id === id ? { ...p, name: name.trim() } : p)),
      'Rename playlist',
    );
  }
  remove(id: string): void {
    if (isTauri()) {
      this.mutate(id, 'delete');
      return;
    }
    this.commit(
      this.items.filter((p) => p.id !== id),
      'Delete playlist',
    );
  }
  pin(id: string): void {
    if (isTauri()) {
      this.mutate(id, 'pin');
      return;
    }
    this.commit(
      this.items.map((p) => (p.id === id ? { ...p, pinned: !p.pinned } : p)),
      'Pin playlist',
    );
  }
  setCover(id: string, cover: Playlist['cover']): void {
    if (
      cover &&
      (!(playlistIcons as readonly string[]).includes(cover.icon) ||
        !(playlistColors as readonly string[]).includes(cover.color))
    )
      throw new Error('Invalid playlist artwork.');
    if (isTauri()) {
      this.mutate(id, 'cover', { cover });
      return;
    }
    this.commit(
      this.items.map((p) => (p.id === id ? { ...p, cover } : p)),
      'Change playlist cover',
    );
  }
  async changeTracks(
    tracks: Track[],
    action: 'playlist-add' | 'playlist-remove',
    playlistId?: string,
    newName?: string,
  ): Promise<void> {
    if (!tracks.length) return;
    if (isTauri()) {
      return this.serialize(async () => {
        const saved = await library.batch(tracks, action, playlistId, newName);
        const refreshTracks = async () => {
          const { refreshCatalogueTracks } = await import('$lib/services/catalogue');
          await refreshCatalogueTracks(saved.tracks);
        };
        const results = await Promise.allSettled([
          this.readSummaries(),
          refreshTracks(),
          undo.refresh(),
        ]);
        if (results[0].status === 'rejected') this.revision++;
        for (const result of results) {
          if (result.status === 'rejected')
            toasts.show(
              `Playlist saved, but its view could not be refreshed: ${String(result.reason)}`,
            );
        }
      });
    }
    const items = [...this.items];
    if (newName !== undefined) {
      if (!newName.trim()) throw new Error('Enter a playlist name.');
      playlistId = crypto.randomUUID();
      items.push({ id: playlistId, name: newName.trim(), tracks: [] });
    }
    const index = items.findIndex((playlist) => playlist.id === playlistId);
    if (index < 0) throw new Error('Playlist not found');
    const playlist = items[index];
    const members = new Map(playlist.tracks.map((track) => [track.id, track]));
    for (const track of tracks) {
      if (action === 'playlist-remove') members.delete(track.id);
      else if (!members.has(track.id)) members.set(track.id, track);
    }
    items[index] = { ...playlist, tracks: [...members.values()] };
    this.commit(items, newName !== undefined ? 'Create playlist' : 'Change playlist tracks');
  }
  replaceTrack(track: Track): void {
    if (isTauri()) {
      this.items = this.items.map((p) =>
        p.artwork?.id === track.id ? { ...p, artwork: track } : p,
      );
      return;
    }
    if (!this.items.some((p) => p.tracks.some((t) => t.id === track.id))) return;
    this.commit(
      this.items.map((p) => ({
        ...p,
        tracks: p.tracks.map((t) => (t.id === track.id ? track : t)),
      })),
    );
  }
}
export const playlists = new PlaylistStore();
