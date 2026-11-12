import { toasts } from './toasts.svelte';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { library } from './library.svelte';
import type { Track } from '$lib/types/music';

interface Progress {
  jobId: string;
  percent: number | null;
  stage: string;
}
export interface DownloadJob extends Progress {
  title: string;
  track: Track;
  error?: string;
  filePath?: string;
}
export class DownloadStore {
  jobs = $state.raw<DownloadJob[]>([]);
  readonly concurrency = 2;
  private running = new Set<string>();
  private started = new Set<string>();
  private cancelled = new Set<string>();
  private suspended = false;
  private batchRevision = 0;
  private activeSources = new Map<string, string>();
  private completions = new Map<string, { promise: Promise<void>; done: () => void }>();
  get activeCount(): number {
    return this.jobs.filter((job) => !this.terminal(job)).length;
  }
  private terminal(job: DownloadJob): boolean {
    return ['completed', 'cancelled', 'failed'].includes(job.stage);
  }
  private update(id: string, changes: Partial<DownloadJob>): void {
    this.jobs = this.jobs.map((job) => (job.jobId === id ? { ...job, ...changes } : job));
  }
  private enqueue(track: Track, batch: DownloadJob[]): Promise<void> | undefined {
    if (!track.youtubeId || library.snapshot(track).downloaded === true) return;
    const duplicate = this.activeSources.get(track.youtubeId);
    if (duplicate) return this.completions.get(duplicate)?.promise;
    const jobId = crypto.randomUUID();
    let done!: () => void;
    const promise = new Promise<void>((resolve) => {
      done = resolve;
    });
    this.completions.set(jobId, { promise, done });
    this.activeSources.set(track.youtubeId, jobId);
    batch.push({ jobId, title: track.title, track, percent: null, stage: 'queued' });
    return promise;
  }
  async start(track: Track): Promise<void> {
    const batch: DownloadJob[] = [];
    const completion = this.enqueue(track, batch);
    if (batch.length) this.jobs = [...this.jobs, ...batch];
    this.pump();
    return completion;
  }
  async startMany(tracks: Track[]): Promise<void> {
    const revision = this.batchRevision;
    for (let offset = 0; offset < tracks.length && revision === this.batchRevision; offset += 100) {
      const batch: DownloadJob[] = [];
      for (const track of tracks.slice(offset, offset + 100)) this.enqueue(track, batch);
      if (batch.length) this.jobs = [...this.jobs, ...batch];
      this.pump();
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
  }
  retry(jobId: string): void {
    const job = this.jobs.find((item) => item.jobId === jobId);
    if (job && ['failed', 'cancelled'].includes(job.stage)) void this.start(job.track);
  }
  clearHistory(): void {
    this.jobs = this.jobs.filter((job) => !this.terminal(job));
  }
  private pump(): void {
    if (this.suspended) return;
    for (const job of this.jobs) {
      if (this.running.size >= this.concurrency) break;
      if (job.stage !== 'queued') continue;
      this.running.add(job.jobId);
      this.update(job.jobId, { stage: 'preparing' });
      void this.transfer(job);
    }
  }
  private async transfer(job: DownloadJob): Promise<void> {
    const { jobId, track } = job;
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await listen<Progress>('download-progress', ({ payload }) => {
        if (payload.jobId !== jobId) return;
        if (this.cancelled.has(jobId)) void this.sendCancel(jobId);
        else this.update(jobId, payload);
      });
      if (this.cancelled.has(jobId)) {
        this.update(jobId, { stage: 'cancelled' });
        return;
      }
      this.started.add(jobId);
      const downloaded = await invoke<Track>('download_track', {
        jobId,
        youtubeId: track.youtubeId,
        metadataSnapshot: track,
      });
      library.applyTrack(downloaded);
      this.update(jobId, { stage: 'completed', percent: 100, filePath: downloaded.filePath });
    } catch (e) {
      const cancelled = this.cancelled.has(jobId) || String(e).includes('dibatalkan');
      if (!cancelled) toasts.show(e);
      this.update(jobId, {
        stage: cancelled ? 'cancelled' : 'failed',
        error: String(e),
      });
    } finally {
      unlisten?.();
      this.started.delete(jobId);
      this.cancelled.delete(jobId);
      this.running.delete(jobId);
      this.activeSources.delete(track.youtubeId!);
      this.completions.get(jobId)?.done();
      this.completions.delete(jobId);
      const history = new Set(
        this.jobs
          .filter((item) => this.terminal(item))
          .slice(-100)
          .map((item) => item.jobId),
      );
      this.jobs = this.jobs.filter((item) => !this.terminal(item) || history.has(item.jobId));
      this.pump();
    }
  }
  async cancel(jobId: string): Promise<void> {
    const job = this.jobs.find((item) => item.jobId === jobId);
    if (!job || this.terminal(job)) return;
    this.cancelled.add(jobId);
    if (!this.running.has(jobId)) {
      this.update(jobId, { stage: 'cancelled' });
      this.completions.get(jobId)?.done();
      this.completions.delete(jobId);
      this.cancelled.delete(jobId);
      this.activeSources.delete(job.track.youtubeId!);
      return;
    }
    this.update(jobId, { stage: 'cancelling' });
    if (!this.started.has(jobId)) return;
    await this.sendCancel(jobId);
  }
  async cancelAll(): Promise<void> {
    this.batchRevision++;
    this.suspended = true;
    try {
      const cancellations: Promise<void>[] = [];
      // Publish one list update, even when thousands of waiting jobs are cancelled.
      this.jobs = this.jobs.map((job) => {
        if (this.terminal(job)) return job;
        if (this.running.has(job.jobId)) {
          this.cancelled.add(job.jobId);
          if (this.started.has(job.jobId)) cancellations.push(this.sendCancel(job.jobId));
          return { ...job, stage: 'cancelling' };
        }
        this.activeSources.delete(job.track.youtubeId!);
        this.completions.get(job.jobId)?.done();
        this.completions.delete(job.jobId);
        return { ...job, stage: 'cancelled' };
      });
      await Promise.all(cancellations);
    } finally {
      this.suspended = false;
      this.pump();
    }
  }
  private async sendCancel(jobId: string): Promise<void> {
    try {
      await invoke('cancel_download', { jobId });
    } catch {
      /* The native queued acknowledgement retries cancellation if registration raced. */
    }
  }
}
export const downloads = new DownloadStore();
