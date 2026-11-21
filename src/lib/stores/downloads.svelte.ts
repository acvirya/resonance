import { toasts } from './toasts.svelte';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { library, type TrackBatchResult } from './library.svelte';
import type { Track } from '$lib/types/music';
import { downloadRepository, type DownloadRepository } from '$lib/services/download-session';
import { undo } from './undo.svelte';
import { SvelteMap } from 'svelte/reactivity';
import { connectivity } from './connectivity.svelte';
import { sourceFailure } from '$lib/services/source-failure';
import {
  matchesDownloadScope,
  type AutomaticDownloadMode,
  type AutomaticDownloadScope,
} from '$lib/types/automatic-download';

interface Progress {
  jobId: string;
  percent: number | null;
  stage: string;
}
export interface DownloadJob extends Progress {
  automatic?: true;
  undoGroupId?: string;
  cancelledByChange?: { id: string; at: number };
  title: string;
  track: Track;
  error?: string;
  filePath?: string;
  networkRetries?: number;
  retryAt?: number;
}
export class DownloadStore {
  private order = $state.raw<string[]>([]);
  private index = new SvelteMap<string, DownloadJob>();
  private waiting = new Set<string>();
  private automaticWaiting = new Set<string>();
  private sources = new Map<string, Set<string>>();
  private automaticScope?: AutomaticDownloadMode;
  private automaticRevision = 0;
  private automaticScan: Promise<void> = Promise.resolve();
  automaticPaused = $state(false);
  private connectionWaiting = new Set<string>();
  private wakeTimer?: ReturnType<typeof setTimeout>;
  connectConnectivity(): () => void {
    const release = connectivity.subscribe(() => {
      this.scheduleWake();
      this.pump();
    });
    this.scheduleWake();
    return () => {
      release();
      clearTimeout(this.wakeTimer);
      this.wakeTimer = undefined;
    };
  }
  private scheduleWake(): void {
    if (!connectivity.online || !this.connectionWaiting.size || this.wakeTimer) return;
    this.wakeTimer = setTimeout(() => {
      this.wakeTimer = undefined;
      void this.wake().catch((error) => toasts.show(error));
    }, 1000);
  }
  private async wake(): Promise<void> {
    if (!connectivity.online) return;
    const batch: DownloadJob[] = [];
    for (const id of this.connectionWaiting) {
      const job = this.index.get(id)!;
      if ((job.retryAt ?? 0) > Date.now()) continue;
      this.update(id, { stage: 'queued', retryAt: undefined });
      batch.push(this.index.get(id)!);
      if (batch.length >= 200) break;
    }
    try {
      await this.persistQueued(batch);
    } finally {
      this.pump();
      this.scheduleWake();
    }
  }
  private history = new Set<string>();
  private cancellationRetention = new Map<
    string,
    {
      ids: Set<string>;
      timer: ReturnType<typeof setTimeout>;
    }
  >();
  private active = $state(0);
  private interrupted = $state(0);
  private dirty = new Map<string, DownloadJob>();
  private removed = new Set<string>();
  private progress = new Map<string, Progress>();
  private progressTimer?: ReturnType<typeof setTimeout>;
  private saveTimer?: ReturnType<typeof setTimeout>;
  get jobIds(): string[] {
    return this.order;
  }
  get hasInterrupted(): boolean {
    return this.interrupted > 0;
  }
  getJob(id: string): DownloadJob {
    return this.index.get(id)!;
  }
  // Snapshots are materialized only for explicit bulk actions/Undo, never progress rendering.
  get jobs(): DownloadJob[] {
    return this.order.map((id) => this.index.get(id)!);
  }
  set jobs(next: DownloadJob[]) {
    this.replace(next);
  }
  private replace(next: DownloadJob[], durable = false): void {
    const keep = new Set(next.map((job) => job.jobId));
    for (const id of this.order) if (!keep.has(id)) this.drop(id, !durable);
    for (const job of next) this.put(job, !durable);
    this.order = next.map((job) => job.jobId);
  }
  private put(job: DownloadJob, dirty = true): void {
    const previous = this.index.get(job.jobId);
    if (previous === job) return;
    if (!previous && job.track.youtubeId) {
      const ids = this.sources.get(job.track.youtubeId) ?? new Set<string>();
      ids.add(job.jobId);
      this.sources.set(job.track.youtubeId, ids);
    }
    if (previous?.cancelledByChange?.id !== job.cancelledByChange?.id)
      this.releaseCancellation(previous);
    this.active += Number(!this.terminal(job)) - Number(!!previous && !this.terminal(previous));
    this.interrupted +=
      Number(job.stage === 'interrupted') - Number(previous?.stage === 'interrupted');
    this.index.set(job.jobId, job);
    if (job.cancelledByChange) this.retainCancellation(job);
    const queued = job.stage === 'queued';
    if (queued && !job.automatic) this.waiting.add(job.jobId);
    else this.waiting.delete(job.jobId);
    if (queued && job.automatic) this.automaticWaiting.add(job.jobId);
    else this.automaticWaiting.delete(job.jobId);
    if (job.stage === 'waiting') {
      this.connectionWaiting.add(job.jobId);
      this.scheduleWake();
    } else this.connectionWaiting.delete(job.jobId);
    if (this.terminal(job) && job.stage !== 'interrupted' && !job.cancelledByChange)
      this.history.add(job.jobId);
    else this.history.delete(job.jobId);
    if (dirty) this.dirty.set(job.jobId, job);
    this.removed.delete(job.jobId);
  }
  private append(batch: DownloadJob[]): void {
    for (const job of batch) this.put(job);
    if (batch.length) this.order = [...this.order, ...batch.map((job) => job.jobId)];
  }
  private drop(id: string, dirty = true): void {
    const job = this.index.get(id);
    if (!job) return;
    this.releaseCancellation(job);
    if (!this.terminal(job)) this.active--;
    if (job.stage === 'interrupted') this.interrupted--;
    this.index.delete(id);
    if (job.track.youtubeId) {
      const ids = this.sources.get(job.track.youtubeId);
      ids?.delete(id);
      if (ids?.size === 0) this.sources.delete(job.track.youtubeId);
    }
    this.waiting.delete(id);
    this.automaticWaiting.delete(id);
    this.connectionWaiting.delete(id);
    this.history.delete(id);
    this.dirty.delete(id);
    if (dirty) this.removed.add(id);
  }
  private releaseCancellation(job?: DownloadJob): void {
    const id = job?.cancelledByChange?.id;
    if (!id) return;
    const retained = this.cancellationRetention.get(id);
    if (!retained) return;
    retained.ids.delete(job!.jobId);
    if (!retained.ids.size) {
      clearTimeout(retained.timer);
      this.cancellationRetention.delete(id);
    }
  }
  private retainCancellation(job: DownloadJob): void {
    const change = job.cancelledByChange!;
    const retained = this.cancellationRetention.get(change.id);
    if (retained) {
      retained.ids.add(job.jobId);
      return;
    }
    const ids = new Set([job.jobId]);
    const timer = setTimeout(
      () => {
        this.cancellationRetention.delete(change.id);
        // Index only this action's rows; progress never scans the full queue.
        for (const id of ids) {
          if (this.index.get(id)?.cancelledByChange?.id === change.id)
            this.update(id, { cancelledByChange: undefined });
        }
        void this.persist().catch((error) => toasts.show(error));
      },
      Math.max(0, Math.min(86_400_000, change.at + 86_400_000 - Date.now())),
    );
    this.cancellationRetention.set(change.id, { ids, timer });
  }
  readonly concurrency = 2;
  private running = new Set<string>();
  private started = new Set<string>();
  private cancelled = new Set<string>();
  private suspended = false;
  private batchRevision = 0;
  private undoneGroups = new Set<string>();
  private activeSources = new Map<string, string>();
  private blockedSources = new Map<string, number>();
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
        for (const job of this.jobs) merged.set(job.jobId, job);
        this.replace([...merged.values()], true);
        this.restored = true;
      }
      await this.reconcile();
      if (this.jobs.some((job) => job.stage === 'interrupted' && !job.automatic))
        toasts.show(
          'Download queue restored. Choose Resume to restart interrupted transfers.',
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
  async reconcile(updated?: ReadonlyMap<string, Track>): Promise<void> {
    const completed = this.jobs.filter(
      (job) => job.stage === 'completed' && (!updated || updated.has(job.track.id)),
    );
    if (!completed.length) return;
    for (let offset = 0; offset < completed.length; offset += 200) {
      const jobs = completed.slice(offset, offset + 200);
      const saved = updated
        ? jobs.map((job) => library.snapshot(updated.get(job.track.id)!))
        : await library.hydrate(jobs.map((job) => job.track));
      for (let i = 0; i < jobs.length; i++) {
        const job = jobs[i];
        if (this.index.get(job.jobId) !== job) continue;
        this.update(job.jobId, {
          track: saved[i],
          ...(!saved[i].downloaded
            ? {
                stage: 'failed',
                error: 'Offline audio is unavailable. Choose Retry to download it again.',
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
    if (this.repository) await this.initialize();
    this.pruneAutomatic();
    const jobs = this.jobs.filter((job) => job.stage === 'interrupted');
    if (jobs.length) this.rememberChange('Resume downloads');
    this.automaticPaused = false;
    const revision = this.batchRevision;
    for (let offset = 0; offset < jobs.length && revision === this.batchRevision; offset += 100) {
      const batch: DownloadJob[] = [];
      for (const previous of jobs.slice(offset, offset + 100)) {
        const job = this.index.get(previous.jobId);
        if (!job || job.stage !== 'interrupted') continue;
        this.queueRetry(job, true, job.automatic);
        batch.push(this.index.get(job.jobId)!);
      }
      await this.persistQueued(batch);
      this.pump();
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
    await this.persist();
    this.pump();
  }
  get activeCount(): number {
    return this.active;
  }
  private terminal(job: DownloadJob): boolean {
    return ['completed', 'cancelled', 'failed', 'interrupted'].includes(job.stage);
  }
  private update(id: string, changes: Partial<DownloadJob>): void {
    const job = this.index.get(id);
    if (job) this.put({ ...job, ...changes });
  }
  private enqueue(
    track: Track,
    batch: DownloadJob[],
    undoGroupId?: string,
    automatic?: true,
  ): Promise<void> | undefined {
    if (
      !track.youtubeId ||
      this.blockedSources.has(track.youtubeId) ||
      library.snapshot(track).downloaded === true
    )
      return;
    const duplicate = this.activeSources.get(track.youtubeId);
    if (duplicate) return this.completions.get(duplicate)?.promise;
    const jobId = crypto.randomUUID();
    let done!: () => void;
    const promise = new Promise<void>((resolve) => {
      done = resolve;
    });
    this.completions.set(jobId, { promise, done });
    this.activeSources.set(track.youtubeId, jobId);
    batch.push({
      jobId,
      title: track.title,
      track,
      percent: null,
      stage: 'queued',
      undoGroupId,
      automatic,
    });
    return promise;
  }
  configureAutomatic(scope: AutomaticDownloadMode): Promise<void> {
    if (scope === this.automaticScope) return Promise.resolve();
    this.automaticScope = scope;
    this.automaticPaused = false;
    this.pruneAutomatic();
    this.pump();
    return this.scanAutomatic();
  }
  scanAutomatic(): Promise<void> {
    const scope = this.automaticScope;
    const revision = ++this.automaticRevision;
    const scan = this.automaticScan
      .catch(() => {})
      .then(async () => {
        await this.initialize();
        if (revision !== this.automaticRevision) return;
        this.pruneAutomatic();
        await this.persist();
        if (!scope || scope === 'off') return;
        let after: string | undefined;
        while (revision === this.automaticRevision) {
          const tracks = await invoke<Track[]>('automatic_download_candidates', { scope, after });
          if (revision !== this.automaticRevision || !tracks?.length) break;
          await this.enqueueAutomatic(tracks, scope);
          after = tracks.at(-1)!.youtubeId;
          await new Promise((resolve) => setTimeout(resolve, 0));
        }
      });
    this.automaticScan = scan;
    return scan;
  }
  async updateAutomaticMembership(tracks: Track[]): Promise<void> {
    const scope = this.automaticScope;
    if (!scope || scope === 'off') return;
    const revision = this.automaticRevision;
    await this.initialize();
    if (scope !== this.automaticScope || revision !== this.automaticRevision) return;
    const pending = new Set<string>();
    for (const track of tracks) {
      for (const id of this.sources.get(track.youtubeId ?? '') ?? []) {
        const job = this.index.get(id)!;
        if (!job.automatic || this.running.has(id)) continue;
        if (this.terminal(job) && job.stage !== 'interrupted') continue;
        if (!matchesDownloadScope(track, scope)) pending.add(id);
        else this.update(id, { track });
      }
    }
    this.dropAutomatic(pending);
    await this.enqueueAutomatic(tracks, scope);
  }
  private pruneAutomatic(): void {
    const pending = new Set<string>();
    for (const id of this.order) {
      const job = this.index.get(id)!;
      if (
        job.automatic &&
        !this.running.has(id) &&
        (!this.terminal(job) || job.stage === 'interrupted') &&
        !matchesDownloadScope(library.snapshot(job.track), this.automaticScope ?? 'off')
      )
        pending.add(id);
    }
    this.dropAutomatic(pending);
  }
  private dropAutomatic(pending: Set<string>): void {
    if (!pending.size) return;
    for (const id of pending) {
      const source = this.index.get(id)?.track.youtubeId;
      if (source && this.activeSources.get(source) === id) this.activeSources.delete(source);
      this.completions.get(id)?.done();
      this.completions.delete(id);
      this.drop(id);
    }
    this.order = this.order.filter((id) => !pending.has(id));
  }
  private async enqueueAutomatic(tracks: Track[], scope: AutomaticDownloadScope): Promise<void> {
    const batch: DownloadJob[] = [];
    const resumed: DownloadJob[] = [];
    for (const candidate of tracks) {
      const track = library.snapshot(candidate);
      if (!track.youtubeId || track.downloaded || !matchesDownloadScope(track, scope)) continue;
      const existing = this.sources.get(track.youtubeId);
      if (existing?.size) {
        for (const id of existing) {
          const job = this.index.get(id)!;
          if (job.automatic && job.stage === 'interrupted' && !this.automaticPaused) {
            this.update(id, { track });
            if (this.queueRetry(this.index.get(id)!, true, true)) resumed.push(this.index.get(id)!);
          }
        }
      } else {
        this.enqueue(track, batch, undefined, true);
      }
    }
    this.append(batch);
    await this.persistQueued([...batch, ...resumed]);
    this.pump();
  }
  private async persistQueued(batch: DownloadJob[]): Promise<void> {
    if (!this.repository) return;
    try {
      await this.persist();
    } catch (error) {
      // No native work may start until its identity is durable. Keep failed writes dirty
      // and expose Resume instead of leaving an unstartable queued row after quota errors.
      for (const queued of batch) {
        const job = this.index.get(queued.jobId);
        if (!job || this.running.has(job.jobId)) continue;
        this.activeSources.delete(job.track.youtubeId!);
        this.completions.get(job.jobId)?.done();
        this.completions.delete(job.jobId);
        this.update(job.jobId, { stage: 'interrupted', error: String(error) });
      }
      throw error;
    }
  }
  async start(track: Track, record = true): Promise<void> {
    if (this.repository) await this.initialize();
    const batch: DownloadJob[] = [];
    const completion = this.enqueue(track, batch);
    if (batch.length) {
      if (record) this.rememberChange('Add download');
      this.append(batch);
    }
    if (this.repository) await this.persistQueued(batch);
    this.pump();
    return completion;
  }
  async startSelection(tracks: Track[]): Promise<void> {
    if (this.repository) await this.initialize();
    const eligible = tracks.filter(
      (track) =>
        track.youtubeId &&
        !library.snapshot(track).downloaded &&
        !this.activeSources.has(track.youtubeId),
    );
    if (!eligible.length) return;
    const revision = this.batchRevision;
    const { changeId: group } = await library.batch(eligible, 'download');
    await undo.refresh();
    if (revision !== this.batchRevision || this.undoneGroups.has(group)) return;
    await this.startMany(eligible, false, group);
  }
  async undoSelection(group: string): Promise<void> {
    if (this.repository) await this.initialize();
    this.undoneGroups.add(group);
    const jobs = this.jobs.filter((job) => job.undoGroupId === group);
    if (!jobs.length) return;
    this.batchRevision++;
    const pending = jobs.flatMap((job) => this.completions.get(job.jobId)?.promise ?? []);
    await Promise.all(jobs.map((job) => this.cancel(job.jobId, false)));
    await Promise.all(pending);
    this.jobs = this.jobs.filter((job) => job.undoGroupId !== group);
    await this.persist();
  }
  /** Stop matching queued/native work before deletion; unrelated sources keep transferring. */
  async withCancelledSources(
    tracks: Track[],
    mutation: () => Promise<TrackBatchResult>,
  ): Promise<TrackBatchResult> {
    if (this.repository) await this.initialize();
    const sources = new Set(tracks.flatMap((track) => track.youtubeId ?? []));
    for (const source of sources)
      this.blockedSources.set(source, (this.blockedSources.get(source) ?? 0) + 1);
    const jobs = this.jobs.filter(
      (job) =>
        sources.has(job.track.youtubeId!) && (!this.terminal(job) || job.stage === 'interrupted'),
    );
    const pending = jobs.flatMap((job) => this.completions.get(job.jobId)?.promise ?? []);
    try {
      await Promise.all(jobs.map((job) => this.cancel(job.jobId, false)));
      await Promise.all(pending);
      const result = await mutation();
      for (const job of jobs) {
        if (this.index.get(job.jobId)?.stage === 'cancelled')
          this.update(job.jobId, { cancelledByChange: { id: result.changeId, at: Date.now() } });
      }
      await this.persist().catch((error) => toasts.show(error));
      return result;
    } catch (error) {
      // A failed catalogue mutation must leave a recoverable plan, never restart it silently.
      for (const job of jobs)
        if (this.index.get(job.jobId)?.stage === 'cancelled')
          this.update(job.jobId, { stage: 'interrupted', percent: null });
      await this.persist().catch((failure) => toasts.show(failure));
      throw error;
    } finally {
      for (const source of sources) {
        const left = this.blockedSources.get(source)! - 1;
        if (left) this.blockedSources.set(source, left);
        else this.blockedSources.delete(source);
      }
      this.pump();
    }
  }
  async restoreCancelledSelection(id: string): Promise<void> {
    for (const job of this.jobs) {
      if (job.stage === 'cancelled' && job.cancelledByChange?.id === id)
        this.update(job.jobId, {
          stage: 'interrupted',
          percent: null,
          error: undefined,
          cancelledByChange: undefined,
        });
    }
    await this.persist().catch((error) => toasts.show(error));
  }
  async startMany(tracks: Track[], record = true, undoGroupId?: string): Promise<void> {
    if (this.repository) await this.initialize();
    let recorded = false;
    const revision = this.batchRevision;
    for (
      let offset = 0;
      offset < tracks.length &&
      revision === this.batchRevision &&
      (!undoGroupId || !this.undoneGroups.has(undoGroupId));
      offset += 100
    ) {
      const batch: DownloadJob[] = [];
      for (const track of tracks.slice(offset, offset + 100))
        this.enqueue(track, batch, undoGroupId);
      if (batch.length) {
        if (record && !recorded) this.rememberChange('Download playlist');
        recorded = true;
        this.append(batch);
      }
      if (this.repository) await this.persistQueued(batch);
      this.pump();
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
  }
  retry(jobId: string): void {
    const job = this.index.get(jobId);
    if (job && ['failed', 'cancelled', 'interrupted'].includes(job.stage)) {
      this.rememberChange('Retry download');
      void this.restart(job).catch((error) => toasts.show(error));
    }
  }
  private queueRetry(
    job: DownloadJob,
    preserveGroup = false,
    automatic?: true,
  ): Promise<void> | undefined {
    const source = job.track.youtubeId;
    if (
      !source ||
      this.blockedSources.has(source) ||
      this.running.has(job.jobId) ||
      this.activeSources.has(source)
    )
      return;
    if (library.snapshot(job.track).downloaded) {
      this.update(job.jobId, { stage: 'completed', percent: 100, error: undefined });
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
      automatic,
      percent: null,
      error: undefined,
      filePath: undefined,
      undoGroupId: preserveGroup ? job.undoGroupId : undefined,
      cancelledByChange: undefined,
      networkRetries: 0,
      retryAt: undefined,
    });
    return promise;
  }
  private async restart(job: DownloadJob): Promise<void> {
    if (this.repository) await this.initialize();
    const promise = this.queueRetry(job);
    if (this.repository) await this.persistQueued([job]);
    this.pump();
    await promise;
  }
  clearHistory(): void {
    const isHistory = (job: DownloadJob) => this.terminal(job) && job.stage !== 'interrupted';
    if (this.jobs.some(isHistory)) this.rememberChange('Clear download history');
    this.jobs = this.jobs.filter((job) => !isHistory(job));
    void this.persist().catch((error) => toasts.show(error));
  }
  private pump(): void {
    if (this.suspended) return;
    this.pumpWaiting(this.waiting);
    if (!this.automaticPaused && this.automaticScope && this.automaticScope !== 'off')
      this.pumpWaiting(this.automaticWaiting, this.automaticScope);
  }
  private pumpWaiting(waiting: Set<string>, scope?: AutomaticDownloadScope): void {
    if (scope && [...this.running].some((id) => this.index.get(id)?.automatic)) return;
    let moved = 0;
    for (const id of waiting) {
      const job = this.index.get(id)!;
      if (this.running.size >= this.concurrency) break;
      if (job.stage !== 'queued' || this.running.has(id)) continue;
      if (this.blockedSources.has(job.track.youtubeId!)) continue;
      if (!connectivity.online) {
        this.update(id, { stage: 'waiting', error: 'Your device is offline.', retryAt: undefined });
        if (++moved >= 200) {
          setTimeout(() => this.pump(), 0);
          break;
        }
        continue;
      }
      this.running.add(job.jobId);
      this.update(job.jobId, { stage: 'preparing' });
      void this.transfer(job, scope);
      if (scope) break;
    }
  }
  private async transfer(job: DownloadJob, automaticScope?: AutomaticDownloadScope): Promise<void> {
    const { jobId, track } = job;
    let unlisten: (() => void) | undefined;
    try {
      // Commit queued/preparing identities before starting external work.
      if (this.repository) await this.persist();
      unlisten = await listen<Progress>('download-progress', ({ payload }) => {
        if (payload.jobId !== jobId) return;
        if (this.cancelled.has(jobId)) void this.sendCancel(jobId);
        else {
          if (payload.stage === 'downloading') connectivity.succeeded();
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
        undoGroupId: job.undoGroupId,
        automaticScope,
      });
      library.applyTrack(downloaded);
      if (!automaticScope) await undo.refresh();
      this.update(jobId, { stage: 'completed', percent: 100, filePath: downloaded.filePath });
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      const cancelled = this.cancelled.has(jobId) || message.startsWith('Download cancelled');
      const continueAutomatic =
        automaticScope &&
        matchesDownloadScope(library.snapshot(track), this.automaticScope ?? 'off');
      if (!cancelled) connectivity.failed(e);
      const retries = this.index.get(jobId)?.networkRetries ?? 0;
      if (
        !cancelled &&
        continueAutomatic &&
        /disk space is low|disk (?:is )?full|not enough space on the disk|os error 112|no space left on device/i.test(
          message,
        )
      ) {
        this.automaticPaused = true;
        this.update(jobId, { stage: 'interrupted', error: message, retryAt: undefined });
        toasts.show(
          'Automatic downloads paused. Free up disk space, then choose Resume in Downloads.',
        );
      } else if (
        !cancelled &&
        sourceFailure(e).retryable &&
        retries < 3 &&
        (!automaticScope || continueAutomatic)
      ) {
        this.update(jobId, {
          stage: 'waiting',
          error: sourceFailure(e).message,
          networkRetries: retries + 1,
          retryAt: Date.now() + [2000, 8000, 30_000][retries],
        });
      } else {
        if (!cancelled) toasts.show(sourceFailure(e).message);
        this.update(jobId, {
          stage: cancelled ? 'cancelled' : 'failed',
          error: sourceFailure(e).message,
          retryAt: undefined,
        });
      }
    } finally {
      this.progress.delete(jobId);
      unlisten?.();
      this.started.delete(jobId);
      this.cancelled.delete(jobId);
      this.running.delete(jobId);
      if (this.index.get(jobId)?.stage !== 'waiting') {
        this.activeSources.delete(track.youtubeId!);
        this.completions.get(jobId)?.done();
        this.completions.delete(jobId);
      }
      // Retention is indexed too: no queue-wide scan after every completed transfer.
      const dropped = new Set<string>();
      while (this.history.size > 200 || (dropped.size > 0 && this.history.size > 100)) {
        const id = this.history.values().next().value!;
        this.drop(id);
        dropped.add(id);
      }
      if (dropped.size) this.order = this.order.filter((id) => !dropped.has(id));
      await this.persist().catch((error) =>
        toasts.show(`Could not save the download queue: ${String(error)}`),
      );
      this.pump();
    }
  }
  private flushProgress(): void {
    this.progressTimer = undefined;
    const updates = this.progress;
    this.progress = new Map();
    for (const [id, progress] of updates) {
      const job = this.index.get(id);
      if (job && !this.terminal(job) && job.stage !== 'cancelling')
        this.put({ ...job, ...progress });
    }
    this.saveTimer ??= setTimeout(() => {
      this.saveTimer = undefined;
      void this.persist().catch((error) =>
        toasts.show(`Could not save the download queue: ${String(error)}`),
      );
    }, 1000);
  }
  async cancel(jobId: string, record = true): Promise<void> {
    const job = this.index.get(jobId);
    if (!job || (this.terminal(job) && job.stage !== 'interrupted')) return;
    if (record) this.rememberChange('Cancel download');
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
    this.automaticRevision++;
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
