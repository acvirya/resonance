import { invoke } from '@tauri-apps/api/core';

interface CoverJob {
  path: string;
  signals: (AbortSignal | undefined)[];
  promise: Promise<string | null>;
  resolve: (value: string | null) => void;
}

/** Shared bounded disk access and LRU cache; virtual scrolling never accumulates every album. */
export class CoverLoader {
  private cache = new Map<string, string | null>();
  private cacheBytes = 0;
  private jobs = new Map<string, CoverJob>();
  private queue: CoverJob[] = [];
  private active = 0;
  constructor(
    private read: (path: string) => Promise<string | null>,
    private concurrency = 4,
    private byteBudget = 8 * 1024 * 1024,
    private entryLimit = 128,
  ) {}
  load(path: string, signal?: AbortSignal): Promise<string | null> {
    if (signal?.aborted) return Promise.resolve(null);
    if (this.cache.has(path)) {
      const cached = this.cache.get(path)!;
      this.cache.delete(path);
      this.cache.set(path, cached);
      return Promise.resolve(cached);
    }
    let job = this.jobs.get(path);
    if (!job) {
      let resolve!: CoverJob['resolve'];
      const promise = new Promise<string | null>((done) => {
        resolve = done;
      });
      job = { path, promise, resolve, signals: [] };
      this.jobs.set(path, job);
      this.queue.push(job);
    }
    job.signals.push(signal);
    this.pump();
    return job.promise;
  }
  private remember(path: string, value: string | null) {
    // Conservative UTF-16 estimate; oversized covers are displayed but never retained.
    const bytes = value ? value.length * 2 : 1;
    if (bytes > this.byteBudget) return;
    this.cache.set(path, value);
    this.cacheBytes += bytes;
    while (this.cache.size > this.entryLimit || this.cacheBytes > this.byteBudget) {
      const oldest = this.cache.keys().next().value!;
      const cover = this.cache.get(oldest);
      this.cacheBytes -= cover ? cover.length * 2 : 1;
      this.cache.delete(oldest);
    }
  }
  private pump() {
    while (this.active < this.concurrency && this.queue.length) {
      const job = this.queue.shift()!;
      if (job.signals.every((signal) => signal?.aborted)) {
        this.jobs.delete(job.path);
        job.resolve(null);
        continue;
      }
      this.active++;
      void this.run(job);
    }
  }
  private async run(job: CoverJob) {
    let value: string | null = null;
    try {
      value = await this.read(job.path);
      // A playback cache object can gain a cover when promoted to a download.
      if (value !== null) this.remember(job.path, value);
    } catch {
      /* Transient read errors can retry when a row re-enters the viewport. */
    } finally {
      this.jobs.delete(job.path);
      this.active--;
      job.resolve(value);
      this.pump();
    }
  }
}

export const covers = new CoverLoader((path) =>
  invoke<string | null>('library_cover', { youtubeId: path }),
);
