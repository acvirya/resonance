import { toasts } from './toasts.svelte';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { library } from './library.svelte';
import type { Track } from '$lib/types/music';
import { downloadRepository, type DownloadRepository } from '$lib/services/download-session';
import { undo } from './undo.svelte';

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
  private items = $state.raw<DownloadJob[]>([]);
  private dirty = new Map<string, DownloadJob>();
  private removed = new Set<string>();
  private progress = new Map<string, Progress>();
  private progressTimer?: ReturnType<typeof setTimeout>;
  private saveTimer?: ReturnType<typeof setTimeout>;
  get jobs(): DownloadJob[] {
    return this.items;
  }
  set jobs(next: DownloadJob[]) {
    const previous = new Map(this.items.map((job) => [job.jobId, job]));
    for (const job of next) {
      if (previous.get(job.jobId) !== job) this.dirty.set(job.jobId, job);
      previous.delete(job.jobId);
      this.removed.delete(job.jobId);
    }
    for (const id of previous.keys()) {
      this.removed.add(id);
      this.dirty.delete(id);
    }
    this.items = next;
  }
  readonly concurrency = 2;
  private running = new Set<string>();
  private started = new Set<string>();
  private cancelled = new Set<string>();
  private suspended = false;
  private batchRevision = 0;
  private activeSources = new Map<string, string>();
  private completions = new Map<string, { promise: Promise<void>; done: () => void }>();
  private initialization: Promise<void> | null = null;
  private restored = false;
  private persistence: Promise<void> = Promise.resolve();
  constructor(private repository?: DownloadRepository) {}
  private rememberChange(label: string): void {
    const saved = this.jobs;
    undo.record(label, async () => {
      await this.cancelAll();
      await Promise.all([...this.completions.values()].map((item) => item.promise));
      // Queue recovery intentionally restarts transfers; it never reuses expiring URLs/partial bytes.
      this.jobs = saved.map((job) =>
        this.terminal(job) ? job : { ...job, stage: 'interrupted', percent: null },
      );
      await this.reconcile();
      await this.persist();
    });
  }
  initialize(): Promise<void> {
    if (this.initialization) return this.initialization;
    const attempt = (async () => {
      if (!this.repository) return;
      if (!this.restored) {
        const saved = await this.repository.read();
        // Local edits and unsaved jobs take precedence over the durable snapshot.
        const merged = new Map(
          saved.filter((job) => !this.removed.has(job.jobId)).map((job) => [job.jobId, job]),
        );
        for (const job of this.items) merged.set(job.jobId, job);
        this.items = [...merged.values()];
        this.restored = true;
      }
      await this.reconcile();
      if (this.jobs.some((job) => job.stage === 'interrupted'))
        toasts.show(
          'Antrean download dipulihkan. Pilih Resume untuk memulai ulang transfer yang terputus.',
          'info',
        );
    })();
    this.initialization = attempt;
    void attempt.catch(() => {
      // A rejected IDB open/read or reconciliation is retryable in this session.
      if (this.initialization === attempt) this.initialization = null;
    });
    return attempt;
  }
  async reconcile(): Promise<void> {
    const completed = this.jobs.filter((job) => job.stage === 'completed');
    if (!completed.length) return;
    for (let offset = 0; offset < completed.length; offset += 200) {
      const jobs = completed.slice(offset, offset + 200);
      const saved = await library.hydrate(jobs.map((job) => job.track));
      for (let i = 0; i < jobs.length; i++) {
        this.update(jobs[i].jobId, {
          track: saved[i],
          ...(!saved[i].downloaded
            ? {
                stage: 'failed',
                error: 'Audio offline tidak tersedia. Retry untuk download ulang.',
              }
            : {}),
        });
      }
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
    await this.persist();
  }
  private persist(): Promise<void> {
    if (!this.repository) return Promise.resolve();
    const write = this.persistence
      .catch(() => {})
      .then(async () => {
        const upsert = [...this.dirty.values()];
        const remove = [...this.removed];
        if (!upsert.length && !remove.length) return;
        await this.repository!.apply({ upsert, remove });
        for (const job of upsert)
          if (this.dirty.get(job.jobId) === job) this.dirty.delete(job.jobId);
        for (const id of remove) this.removed.delete(id);
      });
    this.persistence = write;
    return write;
  }
  async resumeInterrupted(): Promise<void> {
    const jobs = this.jobs.filter((job) => job.stage === 'interrupted');
    if (jobs.length) this.rememberChange('Resume downloads');
    for (let i = 0; i < jobs.length; i++) {
      void this.restart(jobs[i]).catch((error) => toasts.show(error));
      if (i % 100 === 99) await new Promise((resolve) => setTimeout(resolve, 0));
    }
  }
  get activeCount(): number {
    return this.jobs.filter((job) => !this.terminal(job)).length;
  }
  private terminal(job: DownloadJob): boolean {
    return ['completed', 'cancelled', 'failed', 'interrupted'].includes(job.stage);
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
  private async persistQueued(batch: DownloadJob[]): Promise<void> {
    if (!this.repository) return;
    try {
      await this.persist();
    } catch (error) {
      // No native work may start until its identity is durable. Keep failed writes dirty
      // and expose Resume instead of leaving an unstartable queued row after quota errors.
      const ids = new Set(batch.map((job) => job.jobId));
      this.jobs = this.jobs.map((job) => {
        if (!ids.has(job.jobId) || this.running.has(job.jobId)) return job;
        this.activeSources.delete(job.track.youtubeId!);
        this.completions.get(job.jobId)?.done();
        this.completions.delete(job.jobId);
        return { ...job, stage: 'interrupted', error: String(error) };
      });
      throw error;
    }
  }
  async start(track: Track, record = true): Promise<void> {
    if (this.repository) await this.initialize();
    const batch: DownloadJob[] = [];
    const completion = this.enqueue(track, batch);
    if (batch.length) {
      if (record) this.rememberChange('Add download');
      this.jobs = [...this.jobs, ...batch];
    }
    if (this.repository) await this.persistQueued(batch);
    this.pump();
    return completion;
  }
  async startMany(tracks: Track[], record = true): Promise<void> {
    if (this.repository) await this.initialize();
    let recorded = false;
    const revision = this.batchRevision;
    for (let offset = 0; offset < tracks.length && revision === this.batchRevision; offset += 100) {
      const batch: DownloadJob[] = [];
      for (const track of tracks.slice(offset, offset + 100)) this.enqueue(track, batch);
      if (batch.length) {
        if (record && !recorded) this.rememberChange('Download playlist');
        recorded = true;
        this.jobs = [...this.jobs, ...batch];
      }
      if (this.repository) await this.persistQueued(batch);
      this.pump();
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
  }
  retry(jobId: string): void {
    const job = this.jobs.find((item) => item.jobId === jobId);
    if (job && ['failed', 'cancelled', 'interrupted'].includes(job.stage)) {
      this.rememberChange('Retry download');
      void this.restart(job).catch((error) => toasts.show(error));
    }
  }
  private async restart(job: DownloadJob): Promise<void> {
    if (this.repository) await this.initialize();
    const source = job.track.youtubeId;
    if (!source || this.running.has(job.jobId) || this.activeSources.has(source)) return;
    if (library.snapshot(job.track).downloaded) {
      this.update(job.jobId, { stage: 'completed', percent: 100, error: undefined });
      await this.persist();
      return;
    }
    let done!: () => void;
    const promise = new Promise<void>((resolve) => {
      done = resolve;
    });
    this.completions.set(job.jobId, { promise, done });
    this.activeSources.set(source, job.jobId);
    this.update(job.jobId, {
      stage: 'queued',
      percent: null,
      error: undefined,
      filePath: undefined,
    });
    if (this.repository) await this.persistQueued([job]);
    this.pump();
    await promise;
  }
  clearHistory(): void {
    if (this.jobs.some((job) => this.terminal(job))) this.rememberChange('Clear download history');
    this.jobs = this.jobs.filter((job) => !this.terminal(job));
    void this.persist().catch((error) => toasts.show(error));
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
      // Commit queued/preparing identities before starting external work.
      if (this.repository) await this.persist();
      unlisten = await listen<Progress>('download-progress', ({ payload }) => {
        if (payload.jobId !== jobId) return;
        if (this.cancelled.has(jobId)) void this.sendCancel(jobId);
        else {
          this.progress.set(jobId, payload);
          this.progressTimer ??= setTimeout(() => this.flushProgress(), 200);
        }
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
      await undo.refresh();
      this.update(jobId, { stage: 'completed', percent: 100, filePath: downloaded.filePath });
    } catch (e) {
      const cancelled = this.cancelled.has(jobId) || String(e).includes('dibatalkan');
      if (!cancelled) toasts.show(e);
      this.update(jobId, {
        stage: cancelled ? 'cancelled' : 'failed',
        error: String(e),
      });
    } finally {
      this.progress.delete(jobId);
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
      await this.persist().catch((error) =>
        toasts.show(`Antrean download gagal disimpan: ${String(error)}`),
      );
      this.pump();
    }
  }
  private flushProgress(): void {
    this.progressTimer = undefined;
    const updates = this.progress;
    this.progress = new Map();
    this.jobs = this.jobs.map((job) => {
      const progress = updates.get(job.jobId);
      return progress && !this.terminal(job) && job.stage !== 'cancelling'
        ? { ...job, ...progress }
        : job;
    });
    this.saveTimer ??= setTimeout(() => {
      this.saveTimer = undefined;
      void this.persist().catch((error) =>
        toasts.show(`Antrean download gagal disimpan: ${String(error)}`),
      );
    }, 1000);
  }
  async cancel(jobId: string): Promise<void> {
    const job = this.jobs.find((item) => item.jobId === jobId);
    if (!job || (this.terminal(job) && job.stage !== 'interrupted')) return;
    this.rememberChange('Cancel download');
    this.cancelled.add(jobId);
    if (!this.running.has(jobId)) {
      this.update(jobId, { stage: 'cancelled' });
      this.completions.get(jobId)?.done();
      this.completions.delete(jobId);
      this.cancelled.delete(jobId);
      this.activeSources.delete(job.track.youtubeId!);
      await this.persist().catch((error) => toasts.show(error));
      return;
    }
    this.update(jobId, { stage: 'cancelling' });
    if (!this.started.has(jobId)) return;
    await this.sendCancel(jobId);
  }
  async cancelAll(): Promise<void> {
    if (this.activeCount) this.rememberChange('Cancel all downloads');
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
      await this.persist().catch((error) => toasts.show(error));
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
export const downloads = new DownloadStore(downloadRepository);
