import { sessionTrack } from './playback-session';
import type { DownloadJob } from '$lib/stores/downloads.svelte';

export interface DownloadRepository {
  read(): Promise<DownloadJob[]>;
  write(jobs: DownloadJob[]): Promise<void>;
}

/** Only complete snapshots are published. Chunking yields between large batches. */
function open(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open('resonance-downloads', 1);
    request.onupgradeneeded = () => {
      request.result.createObjectStore('jobs');
      request.result.createObjectStore('state');
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
}
function complete(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onabort = tx.onerror = () => reject(tx.error);
  });
}
export function recoverJobs(values: unknown[]): DownloadJob[] {
  const seen = new Set<string>();
  const sources = new Set<string>();
  return values.flatMap((value) => {
    if (!value || typeof value !== 'object') return [];
    const job = value as DownloadJob;
    const track = sessionTrack(job.track);
    if (
      !track ||
      typeof job.jobId !== 'string' ||
      !/^[\w-]{1,100}$/.test(job.jobId) ||
      seen.has(job.jobId)
    )
      return [];
    const terminal = ['completed', 'failed', 'cancelled'].includes(job.stage);
    if (!terminal && sources.has(track.youtubeId!)) return [];
    seen.add(job.jobId);
    if (!terminal) sources.add(track.youtubeId!);
    return [
      {
        jobId: job.jobId,
        track,
        title: track.title,
        stage: job.stage === 'cancelling' ? 'cancelled' : terminal ? job.stage : 'interrupted',
        percent: null,
        ...(typeof job.error === 'string' ? { error: job.error.slice(0, 1000) } : {}),
      },
    ];
  });
}
export const downloadRepository: DownloadRepository = {
  async read() {
    const db = await open();
    try {
      const tx = db.transaction(['jobs', 'state'], 'readonly');
      const chunks: unknown[][] = [];
      let expected = 0;
      const request = tx.objectStore('state').get('snapshot');
      request.onsuccess = () => {
        const header = request.result;
        if (
          !header ||
          typeof header.id !== 'string' ||
          !Number.isSafeInteger(header.chunks) ||
          header.chunks < 0 ||
          header.chunks > 100_000
        )
          return;
        expected = header.chunks;
        for (let i = 0; i < header.chunks; i++) {
          const chunk = tx.objectStore('jobs').get(`${header.id}:${i}`);
          chunk.onsuccess = () => {
            if (Array.isArray(chunk.result)) chunks[i] = chunk.result;
          };
        }
      };
      await complete(tx);
      if (Array.from({ length: expected }, (_, i) => chunks[i]).some((chunk) => !chunk))
        throw new Error('Snapshot antrean download tidak lengkap. Data tersimpan tidak ditimpa.');
      return recoverJobs(chunks.flat());
    } finally {
      db.close();
    }
  },
  async write(jobs) {
    const db = await open();
    const id = crypto.randomUUID();
    const chunks = Math.ceil(jobs.length / 200);
    try {
      for (let i = 0; i < chunks; i++) {
        const tx = db.transaction('jobs', 'readwrite');
        tx.objectStore('jobs').put(
          jobs.slice(i * 200, (i + 1) * 200).map((job) => ({
            jobId: job.jobId,
            track: sessionTrack(job.track),
            stage: job.stage,
            error: job.error,
          })),
          `${id}:${i}`,
        );
        await complete(tx);
        await new Promise((resolve) => setTimeout(resolve, 0));
      }
      const tx = db.transaction(['jobs', 'state'], 'readwrite');
      tx.objectStore('state').put({ id, chunks }, 'snapshot');
      const request = tx.objectStore('jobs').openCursor();
      request.onsuccess = () => {
        const cursor = request.result;
        if (!cursor) return;
        if (!String(cursor.key).startsWith(`${id}:`)) cursor.delete();
        cursor.continue();
      };
      await complete(tx);
    } finally {
      db.close();
    }
  },
};
