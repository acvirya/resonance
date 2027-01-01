import { persistedTrack } from '$lib/services/persisted-track';
import { FORBIDDEN_COOLDOWN_MS, MAX_FORBIDDEN_RETRIES, type DownloadJob } from './download-job';
import { storageFailure } from './storage-failure';

/** Kept in the Undo command while the corresponding entry is absent from IndexedDB. */
export interface HistoryPosition {
  order?: number;
}
export interface DownloadRepository {
  read(): Promise<DownloadJob[]>;
  apply(changes: {
    upsert: DownloadJob[];
    remove: string[];
    positions?: ReadonlyMap<string, HistoryPosition>;
  }): Promise<void>;
}

/** Version 2 atomically migrates the last published v1 snapshot into ordered per-job records. */
export function openDownloads(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open('resonance-downloads', 2);
    request.onupgradeneeded = (event) => {
      const db = request.result;
      const tx = request.transaction!;
      const entries = db.createObjectStore('entries', { keyPath: 'jobId' });
      entries.createIndex('order', 'order', { unique: true });
      if (event.oldVersion === 0) {
        db.createObjectStore('state');
        return;
      }
      const header = tx.objectStore('state').get('snapshot');
      header.onsuccess = () => {
        const value = header.result;
        if (!value) {
          db.deleteObjectStore('jobs');
          return;
        }
        if (
          typeof value.id !== 'string' ||
          !Number.isSafeInteger(value.chunks) ||
          value.chunks < 0 ||
          value.chunks > 100_000
        ) {
          tx.abort();
          return;
        }
        const chunks: unknown[][] = [];
        let left = value.chunks;
        const migrate = () => {
          const jobs = recoverJobs(chunks.flat());
          jobs.forEach((job, order) =>
            entries.put({ jobId: job.jobId, order, job: portableJob(job) }),
          );
          tx.objectStore('state').put(jobs.length, 'nextOrder');
          tx.objectStore('state').delete('snapshot');
          db.deleteObjectStore('jobs');
        };
        if (!left) migrate();
        for (let i = 0; i < value.chunks; i++) {
          const chunk = tx.objectStore('jobs').get(`${value.id}:${i}`);
          chunk.onsuccess = () => {
            if (!Array.isArray(chunk.result)) {
              tx.abort();
              return;
            }
            chunks[i] = chunk.result;
            if (--left === 0) migrate();
          };
        }
      };
    };
    let blocked = false;
    request.onsuccess = () => {
      if (blocked) {
        request.result.close();
        return;
      }
      request.result.onversionchange = () => request.result.close();
      resolve(request.result);
    };
    request.onerror = () => reject(request.error);
    request.onblocked = () => {
      blocked = true;
      reject(new Error('Close any other Resonance windows to update the download queue.'));
    };
  });
}
function portableJob(job: DownloadJob) {
  const track = persistedTrack(job.track);
  return {
    jobId: job.jobId,
    undoGroupId: job.undoGroupId,
    cancelledByChange: job.cancelledByChange,
    automatic: job.automatic,
    storageBlocked: job.storageBlocked,
    track:
      track && job.automatic
        ? { ...track, inLibrary: job.track.inLibrary, isFavorite: job.track.isFavorite }
        : track,
    stage: job.stage,
    error: job.error,
    percent: Number.isFinite(job.percent) ? job.percent : null,
    networkRetries: job.networkRetries,
    forbiddenRetries: job.forbiddenRetries,
    forbiddenUntil: job.forbiddenUntil,
    excludedProvider: job.excludedProvider,
  };
}
function complete(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    let requestError: DOMException | null;
    tx.oncomplete = () => resolve();
    tx.onerror = (event) => {
      if (event.target instanceof IDBRequest) requestError ??= event.target.error;
    };
    tx.onabort = () =>
      reject(requestError ?? tx.error ?? new Error('Download queue write was aborted.'));
  });
}
export function recoverJobs(values: unknown[]): DownloadJob[] {
  const seen = new Set<string>();
  const sources = new Set<string>();
  return values.flatMap((value) => {
    if (!value || typeof value !== 'object') return [];
    const job = value as DownloadJob;
    const track = persistedTrack(job.track);
    if (
      !track ||
      typeof job.jobId !== 'string' ||
      !/^[\w-]{1,100}$/.test(job.jobId) ||
      seen.has(job.jobId)
    )
      return [];
    const stage = job.stage === 'cancelling' ? 'cancelled' : job.stage;
    const storageBlocked =
      stage !== 'completed' &&
      stage !== 'cancelled' &&
      (job.storageBlocked === true ||
        (typeof job.error === 'string' && !!storageFailure(job.error)));
    const interrupted = storageBlocked || !['completed', 'failed', 'cancelled'].includes(stage);
    if (interrupted && sources.has(track.youtubeId!)) return [];
    seen.add(job.jobId);
    if (interrupted) sources.add(track.youtubeId!);
    return [
      {
        jobId: job.jobId,
        ...(typeof job.undoGroupId === 'string' && /^[a-f0-9-]{36}$/i.test(job.undoGroupId)
          ? { undoGroupId: job.undoGroupId }
          : {}),
        ...(job.automatic === true ? { automatic: true } : {}),
        ...(storageBlocked ? { storageBlocked: true } : {}),
        track:
          job.automatic === true
            ? {
                ...track,
                inLibrary: job.track.inLibrary === true,
                isFavorite: job.track.isFavorite === true,
              }
            : track,
        title: track.title,
        ...(job.cancelledByChange &&
        typeof job.cancelledByChange.id === 'string' &&
        /^[a-f0-9-]{36}$/i.test(job.cancelledByChange.id) &&
        Number.isFinite(job.cancelledByChange.at) &&
        job.cancelledByChange.at > Date.now() - 86_400_000
          ? { cancelledByChange: { id: job.cancelledByChange.id, at: job.cancelledByChange.at } }
          : {}),
        stage: interrupted ? 'interrupted' : stage,
        percent: null,
        ...(Number.isInteger(job.networkRetries) &&
        job.networkRetries! >= 0 &&
        job.networkRetries! <= 3
          ? { networkRetries: job.networkRetries }
          : {}),
        ...(Number.isInteger(job.forbiddenRetries) &&
        job.forbiddenRetries! >= 0 &&
        job.forbiddenRetries! <= MAX_FORBIDDEN_RETRIES
          ? { forbiddenRetries: job.forbiddenRetries }
          : {}),
        ...(job.excludedProvider === 'yt-dlp' || job.excludedProvider === 'newpipe'
          ? { excludedProvider: job.excludedProvider }
          : {}),
        ...(Number.isSafeInteger(job.forbiddenUntil) && job.forbiddenUntil! > Date.now()
          ? { forbiddenUntil: Math.min(job.forbiddenUntil!, Date.now() + FORBIDDEN_COOLDOWN_MS) }
          : {}),
        ...(typeof job.error === 'string' ? { error: job.error.slice(0, 1000) } : {}),
      },
    ];
  });
}
export const downloadRepository: DownloadRepository = {
  async read() {
    const db = await openDownloads();
    try {
      const tx = db.transaction('entries', 'readonly');
      const values: unknown[] = [];
      const request = tx.objectStore('entries').index('order').openCursor();
      request.onsuccess = () => {
        const cursor = request.result;
        if (!cursor) return;
        values.push(cursor.value.job);
        cursor.continue();
      };
      await complete(tx);
      return recoverJobs(values);
    } finally {
      db.close();
    }
  },
  async apply({ upsert, remove, positions }) {
    if (!upsert.length && !remove.length) return;
    const db = await openDownloads();
    try {
      const tx = db.transaction(['entries', 'state'], 'readwrite', { durability: 'strict' });
      const entries = tx.objectStore('entries');
      for (const id of remove) {
        const position = positions?.get(id);
        if (position) {
          const entry = entries.get(id);
          entry.onsuccess = () => {
            if (entry.result) position.order = entry.result.order;
          };
        }
        entries.delete(id);
      }
      const state = tx.objectStore('state');
      const counter = state.get('nextOrder');
      counter.onsuccess = () => {
        const first = Number.isSafeInteger(counter.result) ? counter.result : 0;
        let next = first;
        let remaining = upsert.length;
        for (const job of upsert) {
          const existing = entries.get(job.jobId);
          existing.onsuccess = () => {
            // nextOrder is monotonic, so a cleared entry's old slot remains available.
            const order = existing.result?.order ?? positions?.get(job.jobId)?.order ?? next++;
            if (--remaining === 0 && next !== first) state.put(next, 'nextOrder');
            entries.put({
              jobId: job.jobId,
              order,
              job: portableJob(job),
            });
          };
        }
      };
      await complete(tx);
    } finally {
      db.close();
    }
  },
};
