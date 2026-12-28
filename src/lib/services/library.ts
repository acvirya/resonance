import { invoke } from '@tauri-apps/api/core';
import { downloadDir } from '@tauri-apps/api/path';
import type { Track } from '$lib/types/music';
import { readStored, isStringList } from './storage';
import { queryCatalogue } from './catalogue-query';
import { readFolderSnapshots } from './library-snapshots';
import { library } from '$lib/stores/library.svelte';
import { playlists, readStoredPlaylists } from '$lib/stores/playlists.svelte';
import { isTrack } from './tracks';

function legacyFileId(track: Track): string | undefined {
  if (track.source !== 'local' || track.youtubeId || typeof track.filePath !== 'string') return;
  return /(?:^|[\\/])([\w-]{11})\.(?:mp3|m4a|flac|wav|opus|webm|ogg)$/i.exec(track.filePath)?.[1];
}

/** Only an explicit source ID or the exact old downloader filename identifies a legacy download. */
export function migrateTrack(value: Track, downloadRoots: string[] = []): Track | null {
  let id = value.youtubeId;
  if (!id && value.source === 'youtube') id = value.id.replace(/^youtube:/, '');
  const filePath = typeof value.filePath === 'string' ? value.filePath : undefined;
  if (!id && filePath && downloadRoots.length) {
    const parent = filePath.replace(/[\\/][^\\/]+$/, '').replace(/\\/g, '/').toLowerCase();
    if (downloadRoots.some((root) => root.replace(/\\/g, '/').replace(/\/$/, '').toLowerCase() === parent)) {
      id = legacyFileId(value);
    }
  }
  if (typeof id !== 'string' || !/^[\w-]{11}$/.test(id)) return null;
  return {
    ...value,
    id: `youtube:${id}`,
    youtubeId: id,
    filePath,
    source: 'youtube',
    hasEmbeddedCover: false,
  };
}
const tracks = (key: string) =>
  readStored<Track[]>(key, [], (v): v is Track[] => Array.isArray(v) && v.every(isTrack));
export async function migrateLibrary(): Promise<void> {
  if (await invoke<boolean>('library_migration')) return;
  const favoriteIds = new Set(readStored('favorites', [], isStringList));
  const online = tracks('online-favorites');
  for (const track of online) favoriteIds.add(track.id);
  const recent = tracks('recent');
  const oldPlaylists = readStoredPlaylists(readStored);
  const snapshots = await readFolderSnapshots(readStored('folders', [], isStringList));
  const sources = [...snapshots.values(), online, recent, ...oldPlaylists.map(({ tracks }) => tracks)];
  let roots: string[] = [];
  if (sources.some((items) => items.some(legacyFileId))) {
    const { downloadFolder } = readStored<{ downloadFolder?: unknown }>(
      'preferences',
      {},
      (value): value is { downloadFolder?: unknown } => !!value && typeof value === 'object',
    );
    roots = [
      typeof downloadFolder === 'string' && downloadFolder.trim() ? downloadFolder : await downloadDir(),
    ];
  }
  type Entry = { track: Track; library: boolean; favorite: boolean; recent: number | null };
  const batch = new Map<string, Entry>();
  const assets = new Map<string, Track>();
  function add(old: Track, member: boolean, played: number | null = null) {
    const track = migrateTrack(old, roots);
    if (!track) return;
    const previous = batch.get(track.id);
    batch.set(track.id, {
      track,
      library: member || previous?.library || false,
      favorite: favoriteIds.has(old.id) || previous?.favorite || false,
      recent: Math.max(played ?? 0, previous?.recent ?? 0) || null,
    });
    if (track.filePath) assets.set(track.id, track);
  }
  const yieldUi = () => new Promise((resolve) => setTimeout(resolve, 0));
  async function collect(items: Track[], member: boolean, history = false) {
    const now = Date.now();
    for (let i = 0; i < items.length; i++) {
      add(items[i], member, history ? now - i : null);
      if (i % 500 === 499) await yieldUi();
    }
  }
  for (const folder of snapshots.values()) await collect(folder, true);
  await collect(online, true);
  await collect(recent, false, true);
  for (const playlist of oldPlaylists) await collect(playlist.tracks, false);
  const all = [...batch.values()];
  for (let i = 0; i < all.length; i += 200) {
    await invoke('library_import', { tracks: all.slice(i, i + 200) });
    await new Promise((resolve) => setTimeout(resolve, 0));
  }
  // A missing old file preserves the online track. Unexpected I/O failures keep migration retryable.
  for (const track of assets.values()) await invoke('library_migrate_asset', { track });
  for (const playlist of oldPlaylists) {
    for (let offset = 0; offset < Math.max(1, playlist.tracks.length); offset += 200) {
      await invoke('library_migrate_playlist', {
        playlist: {
          ...playlist,
          tracks: playlist.tracks
            .slice(offset, offset + 200)
            .map((track) => migrateTrack(track, roots))
            .filter((t): t is Track => !!t),
        },
        offset,
      });
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
  }
  await invoke('library_migration', { complete: true });
  // v1 localStorage and IndexedDB are retained as a recovery backup.
}
export async function initializeLibrary(report: (message: string) => void): Promise<boolean> {
  let migrated = true;
  try {
    await migrateLibrary();
  } catch (error) {
    migrated = false;
    report(`The collection migration is incomplete: ${String(error)}`);
  } finally {
    // Page reads can begin even if a separate startup view failed to load.
    library.ready = true;
  }
  await Promise.all([
    playlists.hydrate().catch((error) => report(`Could not load playlists: ${String(error)}`)),
    queryCatalogue({ scope: 'recent', limit: 100 })
      .then((page) => {
        const startedPlaying = library.recentTracks;
        const ids = new Set(startedPlaying.map((track) => track.id));
        // Keep playback that started while the first native read was in flight.
        library.recentTracks = [
          ...startedPlaying,
          ...(page?.tracks ?? []).filter((track) => !ids.has(track.id)),
        ].slice(0, 100);
      })
      .catch((error) => report(`Could not load playback history: ${String(error)}`)),
  ]);
  return migrated;
}
