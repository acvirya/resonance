import { SvelteMap } from 'svelte/reactivity';
import type { Track } from '$lib/types/music';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { toasts } from './toasts.svelte';
import { readSaved, save } from '$lib/services/storage';
import { cataloguePageSize, lookupCatalogue, queryCatalogue } from '$lib/services/catalogue-query';
import { library } from './library.svelte';
import { undo } from './undo.svelte';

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
  private membership = new SvelteMap<string, boolean>();
  restore(): void {
    this.items = readStoredPlaylists();
  }
  private tail: Promise<unknown> = Promise.resolve();
  async hydrate(): Promise<void> {
    this.items = (await invoke<Playlist[]>('playlist_catalogue')) ?? [];
    this.membership.clear();
    this.revision++;
  }
  private commit(items: Playlist[], label?: string): void {
    if (label) {
      const previous = this.items;
      undo.record(label, () => {
        this.commit(previous);
        this.revision++;
      });
    }
    save('playlists', items);
    this.items = items;
  }
  private mutate(id: string, action: string, args: Record<string, unknown> = {}): void {
    this.tail = this.tail
      .catch(() => {})
      .then(async () => {
        const items = await invoke<Playlist[]>('playlist_mutate', { id, action, ...args });
        if (items) this.items = items;
        const track = args.track as Track | undefined;
        if (track) {
          const saved = track.youtubeId ? await lookupCatalogue([track.youtubeId]) : [];
          if (saved?.[0]) {
            library.applyTrack(saved[0]);
            library.publishDownloadMembership(saved);
          }
        }
        this.revision++;
        await undo.refresh();
      })
      .catch(async (error) => {
        toasts.show(error);
        this.membership.clear();
        await this.hydrate();
      });
  }
  async refreshAfterRemoval(track: Track): Promise<void> {
    await this.tail;
    this.membership.clear();
    if (isTauri()) await this.hydrate();
    else
      this.commit(
        this.items.map((p) => ({ ...p, tracks: p.tracks.filter((t) => t.id !== track.id) })),
      );
    this.revision++;
  }
  async loadMembership(track: Track): Promise<void> {
    if (!isTauri()) return;
    await this.tail;
    const ids = new Set(
      await invoke<string[]>('playlist_memberships', { youtubeId: track.youtubeId }),
    );
    for (const p of this.items) this.membership.set(`${p.id}\0${track.youtubeId}`, ids.has(p.id));
  }
  async loadMembershipMany(tracks: Track[]): Promise<void> {
    if (!isTauri()) return;
    await this.tail;
    const ids = [...new Set(tracks.flatMap((t) => (t.youtubeId ? [t.youtubeId] : [])))];
    for (let offset = 0; offset < ids.length; offset += 200) {
      const memberships = await invoke<Record<string, string[]>>('playlist_memberships_many', {
        youtubeIds: ids.slice(offset, offset + 200),
      });
      for (const [source, values] of Object.entries(memberships)) {
        const found = new Set(values);
        for (const p of this.items) this.membership.set(`${p.id}\0${source}`, found.has(p.id));
      }
    }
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
  contains(id: string, track: Track): boolean {
    if (isTauri()) return this.membership.get(`${id}\0${track.youtubeId}`) ?? false;
    return !!this.items.find((p) => p.id === id)?.tracks.some((t) => t.id === track.id);
  }
  toggleTrack(id: string, track: Track): void {
    if (isTauri()) {
      this.membership.set(`${id}\0${track.youtubeId}`, !this.contains(id, track));
      this.mutate(id, 'toggle', { track });
      return;
    }
    this.commit(
      this.items.map((p) =>
        p.id === id
          ? {
              ...p,
              tracks: p.tracks.some((t) => t.id === track.id)
                ? p.tracks.filter((t) => t.id !== track.id)
                : [...p.tracks, track],
            }
          : p,
      ),
      'Change playlist tracks',
    );
  }
  add(id: string, track: Track): void {
    if (isTauri()) {
      this.membership.set(`${id}\0${track.youtubeId}`, true);
      this.mutate(id, 'add', { track });
      return;
    }
    this.commit(
      this.items.map((p) =>
        p.id === id && !p.tracks.some((t) => t.id === track.id)
          ? { ...p, tracks: [...p.tracks, track] }
          : p,
      ),
      'Add to playlist',
    );
  }
  removeTrack(id: string, index: number, track?: Track): void {
    if (isTauri()) {
      if (track) this.mutate(id, 'remove', { track });
      return;
    }
    this.commit(
      this.items.map((p) =>
        p.id === id ? { ...p, tracks: p.tracks.filter((_, i) => i !== index) } : p,
      ),
      'Remove from playlist',
    );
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
