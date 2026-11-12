import type { Track } from '$lib/types/music';
import { isPlayable } from './tracks';
import { readSaved, save } from './storage';

export interface PlaybackCheckpoint {
  currentTrack: Track | null;
  currentTime: number;
  volume: number;
  isShuffled: boolean;
  repeatMode: 'off' | 'queue' | 'one';
  history: Track[];
  wasPlaying: boolean;
  queueEmpty?: boolean;
}

/** Keep identities and display metadata, never private paths or expiring stream/proxy URLs. */
export function sessionTrack(value: unknown): Track | null {
  if (!value || typeof value !== 'object') return null;
  const track = value as Track;
  if (!isPlayable(track) || typeof track.title !== 'string') return null;
  const result: Track = {
    id: `youtube:${track.youtubeId}`,
    youtubeId: track.youtubeId,
    source: 'youtube',
    title: track.title.slice(0, 4096),
    duration: Number.isFinite(track.duration) && track.duration > 0 ? track.duration : 0,
  };
  if (typeof track.queueEntryId === 'string' && /^[\w-]{1,100}$/.test(track.queueEntryId))
    result.queueEntryId = track.queueEntryId;
  if (typeof track.rawTitle === 'string') result.rawTitle = track.rawTitle.slice(0, 4096);
  if (typeof track.musicMetadata === 'boolean') result.musicMetadata = track.musicMetadata;
  for (const key of ['artist', 'album'] as const)
    if (
      typeof track[key] === 'string' &&
      (key !== 'artist' || track.rawTitle || track.musicMetadata)
    )
      result[key] = track[key].slice(0, 4096);
  if (typeof track.coverUrl === 'string') {
    try {
      const url = new URL(track.coverUrl);
      if (url.protocol === 'https:' && /(^|\.)ytimg\.com$/.test(url.hostname))
        result.coverUrl = url.href;
    } catch {
      /* Display metadata is optional. */
    }
  }
  return result;
}

export function readPlaybackCheckpoint(): PlaybackCheckpoint | null {
  const value = readSaved<Record<string, unknown> | null>(
    'playback',
    null,
    (v): v is Record<string, unknown> => !!v && typeof v === 'object',
  );
  if (!value) return null;
  return {
    currentTrack: sessionTrack(value.currentTrack),
    currentTime:
      typeof value.currentTime === 'number' && Number.isFinite(value.currentTime)
        ? Math.max(0, value.currentTime)
        : 0,
    volume:
      typeof value.volume === 'number' && Number.isFinite(value.volume)
        ? Math.max(0, Math.min(100, value.volume))
        : 80,
    isShuffled: value.isShuffled === true,
    repeatMode:
      value.repeatMode === 'one' || value.repeatMode === 'queue' ? value.repeatMode : 'off',
    history: Array.isArray(value.history)
      ? value.history
          .slice(-100)
          .map(sessionTrack)
          .filter((t): t is Track => !!t)
      : [],
    wasPlaying: value.wasPlaying === true,
    queueEmpty: value.queueEmpty === true,
  };
}

export function savePlaybackCheckpoint(value: PlaybackCheckpoint): void {
  save('playback', {
    ...value,
    currentTrack: sessionTrack(value.currentTrack),
    history: value.history.slice(-100).map(sessionTrack).filter(Boolean),
  });
}

function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open('resonance-playback', 1);
    request.onupgradeneeded = () => {
      request.result.createObjectStore('chunks');
      request.result.createObjectStore('state');
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}

function complete(transaction: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    transaction.oncomplete = () => resolve();
    transaction.onabort = transaction.onerror = () => reject(transaction.error);
  });
}

/** Chunked asynchronous snapshots keep large queues off synchronous localStorage. */
export async function savePlaybackQueue(tracks: Track[]): Promise<void> {
  const db = await open();
  const revision = crypto.randomUUID();
  const chunks = Math.ceil(tracks.length / 200);
  try {
    for (let i = 0; i < chunks; i++) {
      const transaction = db.transaction('chunks', 'readwrite');
      transaction.objectStore('chunks').put(
        tracks
          .slice(i * 200, (i + 1) * 200)
          .map(sessionTrack)
          .filter(Boolean),
        `${revision}:${i}`,
      );
      await complete(transaction);
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
    // Publish only a complete snapshot; interruption retains the previous queue.
    const transaction = db.transaction(['state', 'chunks'], 'readwrite');
    transaction.objectStore('state').put({ revision, chunks }, 'queue');
    const request = transaction.objectStore('chunks').openCursor();
    request.onsuccess = () => {
      const cursor = request.result;
      if (!cursor) return;
      if (!String(cursor.key).startsWith(`${revision}:`)) cursor.delete();
      cursor.continue();
    };
    await complete(transaction);
  } finally {
    db.close();
  }
}

export async function readPlaybackQueue(): Promise<Track[]> {
  const db = await open();
  try {
    // Read header and chunks in one transaction so a concurrent publication is atomic.
    const transaction = db.transaction(['state', 'chunks'], 'readonly');
    const result: (Track[] | null)[] = [];
    const request = transaction.objectStore('state').get('queue');
    request.onsuccess = () => {
      const header = request.result;
      if (
        !header ||
        typeof header.revision !== 'string' ||
        !Number.isSafeInteger(header.chunks) ||
        header.chunks < 0 ||
        header.chunks > 100_000
      )
        return;
      for (let i = 0; i < header.chunks; i++) {
        const chunk = transaction.objectStore('chunks').get(`${header.revision}:${i}`);
        chunk.onsuccess = () => {
          result[i] = Array.isArray(chunk.result) ? chunk.result : null;
        };
      }
    };
    await complete(transaction);
    const tracks: Track[] = [];
    for (const chunk of result) {
      if (!chunk) return [];
      for (const value of chunk) {
        const track = sessionTrack(value);
        if (track) tracks.push(track);
      }
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
    return tracks;
  } finally {
    db.close();
  }
}
