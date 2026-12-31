import type { Track } from '$lib/types/music';
import { readSaved, save } from '$lib/services/storage';
import { persistedTrack } from '$lib/services/persisted-track';
import { sanitizeRadioSnapshot, type RadioSnapshot } from './radio-session';

const CHUNK_SIZE = 200;

export interface PlaybackCheckpoint {
  currentTrack: Track | null;
  currentTime: number;
  volume: number;
  isShuffled: boolean;
  repeatMode: 'off' | 'queue' | 'one';
  history: Track[];
  wasPlaying: boolean;
  queueEmpty?: boolean;
  queueId?: string;
  queueRevision?: string;
  metadataRevision?: string;
  radio?: RadioSnapshot;
}

interface QueueRevision {
  revision: string;
  metadataRevision?: string;
}

export interface SavedQueue extends QueueRevision {
  tracks: Track[];
  needsRebuild?: boolean;
}

export interface PlaybackSnapshot extends SavedQueue {
  checkpoint: PlaybackCheckpoint | null;
}

export function readPlaybackCheckpoint(): PlaybackCheckpoint | null {
  return parseCheckpoint(
    readSaved('playback', null, (v): v is Record<string, unknown> => !!v && typeof v === 'object'),
  );
}

function parseCheckpoint(input: unknown): PlaybackCheckpoint | null {
  if (!input || typeof input !== 'object') return null;
  const value = input as Record<string, unknown>;
  return {
    currentTrack: persistedTrack(value.currentTrack),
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
          .map(persistedTrack)
          .filter((t): t is Track => !!t)
      : [],
    wasPlaying: value.wasPlaying === true,
    queueEmpty: value.queueEmpty === true,
    // Discard only the invalid identity so restored playback can still log events.
    queueId: typeof value.queueId === 'string' && /^[\w-]{1,128}$/.test(value.queueId)
      ? value.queueId
      : undefined,
    queueRevision: typeof value.queueRevision === 'string' ? value.queueRevision : undefined,
    metadataRevision:
      typeof value.metadataRevision === 'string' ? value.metadataRevision : undefined,
    radio: sanitizeRadioSnapshot(value.radio),
  };
}

function sanitizeCheckpoint(value: PlaybackCheckpoint): PlaybackCheckpoint {
  return {
    ...value,
    currentTrack: persistedTrack(value.currentTrack),
    radio: sanitizeRadioSnapshot(value.radio),
    history: value.history
      .slice(-100)
      .map(persistedTrack)
      .filter((track): track is Track => !!track),
  };
}

export function savePlaybackCheckpoint(value: PlaybackCheckpoint): void {
  save('playback', sanitizeCheckpoint(value));
}

export function selectPlaybackCheckpoint(
  snapshot: PlaybackSnapshot | null,
  latest: PlaybackCheckpoint | null,
): PlaybackCheckpoint | null {
  if (!snapshot) return latest;
  if (
    latest?.queueRevision === snapshot.revision &&
    latest?.metadataRevision === snapshot.metadataRevision
  )
    return latest;
  if (snapshot.checkpoint) return snapshot.checkpoint;
  // Older IndexedDB snapshots only contain queue chunks and their ID.
  if (latest && !latest.queueRevision) return latest;
  // Preserve intact chunks when the separate position is lost or belongs to
  // another queue. Never resume an unrelated track on reload.
  return snapshot.tracks.length ? parseCheckpoint({}) : null;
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

/** Return null when occurrence identities or their order have changed. */
export function changedPlaybackChunks(previous: Track[], next: Track[]): number[] | null {
  if (previous.length !== next.length) return null;
  const changed = new Set<number>();
  for (let i = 0; i < next.length; i++) {
    const before = previous[i];
    const after = next[i];
    if (
      !before.queueEntryId ||
      before.queueEntryId !== after.queueEntryId ||
      before.youtubeId !== after.youtubeId
    )
      return null;
    const chunk = Math.floor(i / CHUNK_SIZE);
    if (
      before !== after &&
      !changed.has(chunk) &&
      JSON.stringify(persistedTrack(before)) !== JSON.stringify(persistedTrack(after))
    )
      changed.add(chunk);
  }
  return [...changed];
}

function storedChunk(tracks: Track[], index: number) {
  return tracks
    .slice(index * CHUNK_SIZE, (index + 1) * CHUNK_SIZE)
    .map(persistedTrack)
    .filter(Boolean);
}

function checkpointFor(state: PlaybackCheckpoint, revision: QueueRevision) {
  return sanitizeCheckpoint({
    ...state,
    queueRevision: revision.revision,
    metadataRevision: revision.metadataRevision,
  });
}

async function patchPlaybackQueue(
  db: IDBDatabase,
  tracks: Track[],
  changed: number[],
  previous: QueueRevision,
  latestCheckpoint: () => PlaybackCheckpoint,
): Promise<QueueRevision | null> {
  const transaction = db.transaction(['state', 'chunks'], 'readwrite');
  const state = transaction.objectStore('state');
  const request = state.get('queue');
  let revision: QueueRevision | null = null;
  request.onsuccess = () => {
    const header = request.result;
    if (
      header?.revision !== previous.revision ||
      header.metadataRevision !== previous.metadataRevision ||
      header.chunks !== Math.ceil(tracks.length / CHUNK_SIZE)
    )
      return;
    revision = { revision: previous.revision, metadataRevision: crypto.randomUUID() };
    const chunks = transaction.objectStore('chunks');
    for (const index of changed) {
      chunks.put(storedChunk(tracks, index), `${revision.revision}:${index}`);
    }
    state.put(
      { ...header, ...revision, checkpoint: checkpointFor(latestCheckpoint(), revision) },
      'queue',
    );
  };
  await complete(transaction);
  return revision;
}

/** Chunked asynchronous snapshots keep large queues off synchronous localStorage. */
export async function savePlaybackQueue(
  tracks: Track[],
  latestCheckpoint: () => PlaybackCheckpoint,
  previous?: SavedQueue | null,
): Promise<SavedQueue> {
  const changed = previous && !previous.needsRebuild
    ? changedPlaybackChunks(previous.tracks, tracks)
    : null;
  if (previous && changed?.length === 0) return { ...previous, tracks };
  const db = await open();
  const revision = crypto.randomUUID();
  const chunks = Math.ceil(tracks.length / CHUNK_SIZE);
  try {
    if (previous && changed) {
      const patched = await patchPlaybackQueue(db, tracks, changed, previous, latestCheckpoint);
      if (patched) return { ...patched, tracks };
    }
    // IndexedDB serializes full replacements across windows and rolls back the clear on failure.
    const transaction = db.transaction(['state', 'chunks'], 'readwrite');
    const store = transaction.objectStore('chunks');
    let index = 0;
    const writeNext = () => {
      if (index < chunks) {
        const request = store.put(storedChunk(tracks, index), `${revision}:${index}`);
        index++;
        request.onsuccess = writeNext;
      } else {
        const checkpoint = checkpointFor(latestCheckpoint(), { revision });
        transaction.objectStore('state').put({ revision, chunks, checkpoint }, 'queue');
      }
    };
    store.clear().onsuccess = writeNext;
    await complete(transaction);
    return { tracks, revision };
  } finally {
    db.close();
  }
}

export async function readPlaybackSnapshot(): Promise<PlaybackSnapshot | null> {
  const db = await open();
  try {
    // Read header and chunks in one transaction so a concurrent publication is atomic.
    const transaction = db.transaction(['state', 'chunks'], 'readonly');
    let revision: string | undefined;
    let metadataRevision: string | undefined;
    let checkpoint: PlaybackCheckpoint | null = null;
    let chunkCount = 0;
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
      revision = header.revision;
      if (typeof header.metadataRevision === 'string') metadataRevision = header.metadataRevision;
      checkpoint = parseCheckpoint(header.checkpoint);
      chunkCount = header.chunks;
      for (let i = 0; i < chunkCount; i++) {
        const chunk = transaction.objectStore('chunks').get(`${header.revision}:${i}`);
        chunk.onsuccess = () => {
          result[i] = Array.isArray(chunk.result) ? chunk.result : null;
        };
      }
    };
    await complete(transaction);
    if (request.result === undefined) return null;
    if (!revision || result.length !== chunkCount) throw new Error('Invalid playback snapshot');
    const tracks: Track[] = [];
    let needsRebuild = false;
    for (const [index, chunk] of result.entries()) {
      if (!chunk) throw new Error('Missing playback queue chunk');
      const start = tracks.length;
      for (const value of chunk) {
        const track = persistedTrack(value);
        if (track) tracks.push(track);
      }
      // A partial recovery can shift every subsequent chunk boundary. The next
      // edit must replace the snapshot in one transaction, never patch those offsets.
      const count = tracks.length - start;
      if (count !== chunk.length || !count || count > CHUNK_SIZE ||
          (index < chunkCount - 1 && count !== CHUNK_SIZE)) needsRebuild = true;
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
    return { tracks, revision, metadataRevision, checkpoint, needsRebuild };
  } finally {
    db.close();
  }
}
