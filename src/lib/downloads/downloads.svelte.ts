import {
  FORBIDDEN_COOLDOWN_MS,
  MAX_FORBIDDEN_RETRIES,
  type DownloadJob,
  type DownloadProgress,
} from './download-job';
import { toasts } from '$lib/stores/toasts.svelte';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { library, type TrackBatchResult } from '$lib/stores/library.svelte';
import type { Track } from '$lib/types/music';
import { downloadRepository, type DownloadRepository, type HistoryPosition } from './download-session';
import { undo } from '$lib/stores/undo.svelte';
import { SvelteMap, SvelteSet } from 'svelte/reactivity';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { clientNetworkFailure, sourceFailure } from '$lib/services/source-failure';
import { releaseListener } from '$lib/services/subscribe-with-retry';
import { recordError } from '$lib/services/error-log';
import { storageFailure } from './storage-failure';
import {
  matchesDownloadScope,
  type AutomaticDownloadMode,
  type AutomaticDownloadScope,
} from './automatic-download';

interface DownloadChange {
  undone: boolean;
  // A missing previous value means this operation created the job.
  previous: Map<string, DownloadJob | undefined>;
}

function isForbiddenResponse(message: string): boolean {
  return /\b(?:HTTP(?:\s+error)?|status(?:\s+code)?)[\s:]+403\b|\b403\s+Forbidden\b/i.test(message);
}

export class DownloadStore {
  private order = $state.raw<string[]>([]);
  private index = new SvelteMap<string, DownloadJob>();
  private waiting = new Set<string>();
  private automaticWaiting = new Set<string>();
  private sources = new Map<string, Set<string>>();
  private automaticScope?: AutomaticDownloadMode;
  private automaticRevision = 0;
  private checkingAutomatic = false;
  private automaticScan: Promise<void> = Promise.resolve();
  storagePaused = $state(false);
  private storageWaiting = new SvelteSet<string>();
  private storageTimer?: ReturnType<typeof setTimeout>;
  private storageRecovery?: Promise<boolean>;
  private storageRequired = 0;
  private storageDelay = 5000;
  private storageWatch = false;
  private automaticRescan = false;
  private connectionWaiting = new Set<string>();
  private wakeTimer?: ReturnType<typeof setTimeout>;
  private transferTimer?: ReturnType<typeof setTimeout>;
  private nextTransferAt = 0;
  private forbiddenJobId?: string;
  connectConnectivity(): () => void {
    this.storageWatch = true;
    const release = connectivity.subscribe(() => {
      this.scheduleWake(true);
      this.pump();
    });
    this.scheduleWake();
    this.scheduleStorageProbe();
    this.pump();
    return () => {
      release();
      this.storageWatch = false;
      clearTimeout(this.storageTimer);
      this.storageTimer = undefined;
      clearTimeout(this.wakeTimer);
      this.wakeTimer = undefined;
      clearTimeout(this.transferTimer);
      this.transferTimer = undefined;
    };
  }
  private scheduleWake(reconnected = false): void {
    if (reconnected) {
      clearTimeout(this.wakeTimer);
      this.wakeTimer = undefined;
    }
    if (
      this.storagePaused ||
      !connectivity.online ||
      !this.connectionWaiting.size ||
      this.wakeTimer
    )
      return;
    this.wakeTimer = setTimeout(() => {
      this.wakeTimer = undefined;
      void this.wake(reconnected).catch((error) => toasts.show(error));
    }, 1000);
  }
  private async wake(reconnected: boolean): Promise<void> {
    if (this.storagePaused || !connectivity.online) return;
    const batch: DownloadJob[] = [];
    for (const id of this.connectionWaiting) {
      const job = this.index.get(id)!;
      const resume = reconnected && job.error === 'Waiting for connection';
      if (!resume && (job.retryAt ?? 0) > Date.now()) continue;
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
  private history = new SvelteSet<string>();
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
  private historyPositions = new Map<string, HistoryPosition>();
  private progress = new Map<string, DownloadProgress>();
  private progressTimer?: ReturnType<typeof setTimeout>;
  private saveTimer?: ReturnType<typeof setTimeout>;
  get jobIds(): string[] {
    return this.order;
  }
  get hasInterrupted(): boolean {
    return this.interrupted > 0;
  }
  get canClearHistory(): boolean {
    return this.history.size > 0;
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
    if (job.stage === 'cooldown') this.forbiddenJobId = job.jobId;
    else if (this.forbiddenJobId === job.jobId) this.forbiddenJobId = undefined;
    if (job.stage === 'interrupted' && job.storageBlocked) {
      this.storageWaiting.add(job.jobId);
      // Undo can restore a blocked job after a successful probe cleared the pause.
      this.pauseForStorage();
    } else this.storageWaiting.delete(job.jobId);
    this.indexHistory(job);
    if (dirty) this.dirty.set(job.jobId, job);
    this.removed.delete(job.jobId);
  }
  private indexHistory(job: DownloadJob): void {
    if (this.terminal(job) && job.stage !== 'interrupted' && !job.cancelledByChange &&
        !this.pendingCancellations.has(job.jobId))
      this.history.add(job.jobId);
    else this.history.delete(job.jobId);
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
    if (this.forbiddenJobId === id) this.forbiddenJobId = undefined;
    this.storageWaiting.delete(id);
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
  private running = new Set<string>();
  private started = new Set<string>();
  private cancelled = new Set<string>();
  private suspended = false;
  private batchRevision = 0;
  private startingSelections = new Map<string, { undone: boolean }>();
  private activeSources = new Map<string, string>();
  private blockedSources = new Map<string, number>();
  private pendingCancellations = new Map<string, number>();
  private completions = new Map<string, { promise: Promise<void>; done: () => void }>();
  private releaseJob({ jobId, track }: DownloadJob): void {
    const source = track.youtubeId;
    if (source && this.activeSources.get(source) === jobId) this.activeSources.delete(source);
    this.completions.get(jobId)?.done();
    this.completions.delete(jobId);
  }
  private initialization: Promise<void> | null = null;
  private restored = false;
  private persistence: Promise<void> = Promise.resolve();
  constructor(private repository?: DownloadRepository) {}
  private rememberChange(label: string, jobs: DownloadJob[] = []): DownloadChange {
    const change: DownloadChange = {
      undone: false,
      previous: new Map(jobs.map((job) => [job.jobId, job])),
    };
    undo.record(label, async () => {
      change.undone = true;
      await this.restoreChange(change.previous);
      await this.persist();
    });
    return change;
  }
  private async restoreChange(previous: DownloadChange['previous'], order?: string[]): Promise<void> {
    const pending: Promise<void>[] = [];
    for (const id of previous.keys()) {
      const current = this.index.get(id);
      if (!current || this.terminal(current)) continue;
      const completion = this.completions.get(id);
      if (completion) pending.push(completion.promise);
      if (current.stage !== 'cancelling') this.cancelTransfer(current, pending);
    }
    if (pending.length) await Promise.all(pending);

    const restored: DownloadJob[] = [];
    const missing: string[] = [];
    let removed = false;
    for (const [id, job] of previous) {
      if (!job) {
        this.drop(id);
        removed = true;
        continue;
      }
      if (!this.index.has(id)) missing.push(id);
      // Partial audio and expiring URLs cannot be reused after cancellation.
      this.put(this.terminal(job) ? job : { ...job, stage: 'interrupted', percent: null });
      if (job.stage === 'completed') restored.push(job);
    }
    if (order || missing.length || removed) {
      const ids = new Set([...(order ?? []), ...this.order, ...missing]);
      this.order = [...ids].filter((id) => this.index.has(id));
    }
    if (restored.length) await this.reconcileCompleted(restored);
  }
  initialize(): Promise<void> {
    if (this.initialization) return this.initialization;
    const attempt = (async () => {
      if (!this.repository) return;
      if (!this.restored) {
        const saved = await this.repository.read();
        for (const job of saved) {
          this.nextTransferAt = Math.max(this.nextTransferAt, job.forbiddenUntil ?? 0);
        }
        // Local edits and unsaved jobs take precedence over the durable snapshot.
        const merged = new Map(
          saved.filter((job) => !this.removed.has(job.jobId)).map((job) => [job.jobId, job]),
        );
        for (const job of this.jobs) merged.set(job.jobId, job);
        this.replace([...merged.values()], true);
        this.restored = true;
      }
      await this.reconcile();
      if (
        this.jobs.some(
          (job) => job.stage === 'interrupted' && !job.automatic && !job.storageBlocked,
        )
      )
        toasts.show(
          'Download queue restored. Choose Resume to restart interrupted transfers.',
          'info',
        );
    })();
    this.initialization = attempt;
    void attempt.catch((error) => {
      // A rejected IDB open/read or reconciliation is retryable in this session.
      if (this.initialization === attempt) this.initialization = null;
      const failure = storageFailure(error);
      if (failure) this.pauseForStorage(failure);
    });
    return attempt;
  }
  async reconcile(updated?: ReadonlyMap<string, Track>): Promise<void> {
    const completed = this.jobs.filter(
      (job) => job.stage === 'completed' && (!updated || updated.has(job.track.id)),
    );
    if (!completed.length) return;
    await this.reconcileCompleted(completed, updated);
    await this.persist();
  }
  private async reconcileCompleted(
    jobsToCheck: DownloadJob[],
    updated?: ReadonlyMap<string, Track>,
  ): Promise<void> {
    for (let offset = 0; offset < jobsToCheck.length; offset += 200) {
      const jobs = jobsToCheck.slice(offset, offset + 200);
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
  }
  private persist(): Promise<void> {
    if (!this.repository) return Promise.resolve();
    const write = this.persistence
      .catch(() => {})
      .then(async () => {
        const upsert = [...this.dirty.values()];
        const remove = [...this.removed];
        if (!upsert.length && !remove.length) return;
        const positions = this.historyPositions.size ? new Map(this.historyPositions) : undefined;
        await this.repository!.apply({ upsert, remove, positions });
        for (const job of upsert) {
          if (this.dirty.get(job.jobId) === job) this.dirty.delete(job.jobId);
          if (!this.removed.has(job.jobId)) this.historyPositions.delete(job.jobId);
        }
        for (const id of remove) {
          this.removed.delete(id);
          if (!this.dirty.has(id)) this.historyPositions.delete(id);
        }
      })
      .catch((error) => {
        const failure = storageFailure(error);
        if (failure) this.pauseForStorage(failure);
        throw error;
      });
    this.persistence = write;
    return write;
  }
  private pauseForStorage(failure?: ReturnType<typeof storageFailure>): void {
    this.storageRequired = Math.max(this.storageRequired, failure?.requiredBytes ?? 0);
    if (!this.storagePaused) {
      this.storagePaused = true;
      toasts.show('Downloads paused. They will resume automatically when disk space is available.');
    }
    this.scheduleStorageProbe();
  }
  private scheduleStorageProbe(): void {
    if (!this.storageWatch || !this.storagePaused || this.storageTimer || this.storageRecovery)
      return;
    this.storageTimer = setTimeout(() => {
      this.storageTimer = undefined;
      this.storageDelay = Math.min(60_000, this.storageDelay * 2);
      void this.recoverStorage();
    }, this.storageDelay);
  }
  private recoverStorage(): Promise<boolean> {
    if (this.storageRecovery) return this.storageRecovery;
    clearTimeout(this.storageTimer);
    this.storageTimer = undefined;
    const recovery = this.resumeStorage()
      .catch(() => false)
      .finally(() => {
        this.storageRecovery = undefined;
        this.scheduleStorageProbe();
      });
    this.storageRecovery = recovery;
    return recovery;
  }
  private async resumeStorage(): Promise<boolean> {
    const requiredBytes = this.storageThreshold();
    if (!(await invoke<boolean>('storage_can_resume', { requiredBytes }))) return false;
    await this.initialize();
    if (requiredBytes < this.storageThreshold()) return false;
    // A successful filesystem probe can still leave WebView storage out of quota.
    await this.persist();
    if (this.automaticScope) this.pruneAutomatic();
    const jobs = [...this.storageWaiting].map((id) => this.index.get(id)!);
    await this.resumeJobs(jobs);
    if (this.storageWaiting.size || requiredBytes < this.storageRequired) return false;
    this.storageRequired = 0;
    this.storagePaused = false;
    this.scheduleWake();
    this.pump();
    if (this.automaticRescan) void this.scanAutomatic().catch((error) => toasts.show(error));
    return true;
  }
  private storageThreshold(): number {
    let required = this.storageRequired;
    for (const id of this.storageWaiting)
      required = Math.max(required, storageFailure(this.index.get(id)?.error)?.requiredBytes ?? 0);
    return required;
  }
  async resumeInterrupted(): Promise<void> {
    const revision = this.batchRevision;
    if (this.storagePaused && !(await this.recoverStorage())) return;
    if (this.repository) await this.initialize();
    if (revision !== this.batchRevision) return;
    if (this.automaticRescan) {
      await this.scanAutomatic({ resumeInterrupted: false });
      if (revision !== this.batchRevision || this.storagePaused) return;
    }
    this.pruneAutomatic();
    const jobs = this.jobs.filter((job) => job.stage === 'interrupted' && !job.storageBlocked);
    await this.resumeJobs(jobs, true);
  }
  private async resumeJobs(jobs: DownloadJob[], record = false): Promise<void> {
    let change: DownloadChange | undefined;
    const revision = this.batchRevision;
    for (let offset = 0; offset < jobs.length && revision === this.batchRevision; offset += 100) {
      if (change?.undone) break;
      const batch: DownloadJob[] = [];
      for (const previous of jobs.slice(offset, offset + 100)) {
        const job = this.index.get(previous.jobId);
        if (!job || job.stage !== 'interrupted') continue;
        if (this.queueRetry(job, true, job.automatic)) batch.push(this.index.get(job.jobId)!);
        if (record && this.index.get(job.jobId) !== job) {
          change ??= this.rememberChange('Resume downloads');
          change.previous.set(job.jobId, job);
        }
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
    if ([...(this.sources.get(track.youtubeId) ?? [])].some((id) => this.storageWaiting.has(id)))
      return;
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
    if (!scope || scope === 'off') this.pruneAutomatic();
    return this.scanAutomatic();
  }
  refreshAutomaticMembership(options?: { resumeInterrupted?: boolean }): Promise<void> {
    if (!this.automaticScope || this.automaticScope === 'off') return Promise.resolve();
    return this.scanAutomatic(options);
  }
  scanAutomatic({ resumeInterrupted = true } = {}): Promise<void> {
    const scope = this.automaticScope;
    const revision = ++this.automaticRevision;
    // Connectivity and cooldown timers can wake the queue during membership checks.
    this.checkingAutomatic = true;
    const scan = this.automaticScan
      .catch(() => {})
      .then(async () => {
        await this.initialize();
        if (revision !== this.automaticRevision) return;
        if (scope && scope !== 'off') {
          const pending = this.jobs.filter((job) =>
            job.automatic && !this.running.has(job.jobId) &&
            (!this.terminal(job) || job.stage === 'interrupted'));
          for (let offset = 0; offset < pending.length; offset += 200) {
            const page = pending.slice(offset, offset + 200);
            const saved = await library.hydrate(page.map((job) => job.track));
            if (revision !== this.automaticRevision) return;
            page.forEach((job, i) => {
              if (this.index.get(job.jobId) === job) this.update(job.jobId, { track: saved[i] });
            });
          }
        }
        this.pruneAutomatic();
        this.automaticRescan = false;
        if (this.storagePaused) {
          this.automaticRescan = !!scope && scope !== 'off';
          return;
        }
        await this.persist();
        if (revision !== this.automaticRevision) return;
        this.checkingAutomatic = false;
        this.pump();
        if (!scope || scope === 'off') return;
        let after: string | undefined;
        while (revision === this.automaticRevision && !this.storagePaused) {
          const before = new Map(library.rememberedTracks().map((track) => [track.id, track]));
          const tracks = await invoke<Track[]>('automatic_download_candidates', { scope, after });
          if (revision !== this.automaticRevision || this.storagePaused) break;
          if (!tracks?.length) return;
          for (const track of tracks) {
            const current = library.snapshot(track);
            if (current === track || current === before.get(track.id)) library.remember(track);
          }
          await this.enqueueAutomatic(tracks, scope, resumeInterrupted);
          after = tracks.at(-1)!.youtubeId;
          await new Promise((resolve) => setTimeout(resolve, 0));
        }
        if (revision === this.automaticRevision) this.automaticRescan = this.storagePaused;
      })
      .catch((error) => {
        if (revision === this.automaticRevision) {
          if (this.deferAutomatic(error)) return;
          if (this.checkingAutomatic) {
            // A failed membership read or admission write must not release stale
            // work on the next connectivity wake or strand a dirty queued row.
            for (const job of this.jobs) {
              if (job.automatic && !this.running.has(job.jobId) && !this.terminal(job)) {
                this.releaseJob(job);
                this.update(job.jobId, { stage: 'interrupted', error: String(error), percent: null });
              }
            }
            this.automaticRescan = !!scope && scope !== 'off';
            this.checkingAutomatic = false;
          }
          this.pump();
        }
        throw error;
      });
    this.automaticScan = scan;
    return scan;
  }
  async updateAutomaticMembership(tracks: Track[]): Promise<void> {
    try {
      await this.applyAutomaticMembership(tracks);
    } catch (error) {
      if (!this.deferAutomatic(error)) throw error;
    }
  }
  private deferAutomatic(error: unknown): boolean {
    const failure = storageFailure(error);
    if (!failure) return false;
    this.automaticRescan = !!this.automaticScope && this.automaticScope !== 'off';
    this.pauseForStorage(failure);
    return true;
  }
  private async applyAutomaticMembership(tracks: Track[]): Promise<void> {
    const scope = this.automaticScope;
    if (!scope || scope === 'off') return;
    if (this.storagePaused) {
      this.automaticRescan = true;
      return;
    }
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
      this.releaseJob(this.index.get(id)!);
      this.drop(id);
    }
    this.order = this.order.filter((id) => !pending.has(id));
  }
  private async enqueueAutomatic(
    tracks: Track[],
    scope: AutomaticDownloadScope,
    resumeInterrupted = true,
  ): Promise<void> {
    const batch: DownloadJob[] = [];
    const resumed: DownloadJob[] = [];
    for (const candidate of tracks) {
      const track = library.snapshot(candidate);
      if (!track.youtubeId || track.downloaded || !matchesDownloadScope(track, scope)) continue;
      const existing = this.sources.get(track.youtubeId);
      if (existing?.size) {
        if (!resumeInterrupted) continue;
        for (const id of existing) {
          const job = this.index.get(id)!;
          if (
            job.automatic &&
            job.stage === 'interrupted' &&
            !job.storageBlocked &&
            !this.storagePaused
          ) {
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
        if (job !== queued || job.stage !== 'queued') continue;
        this.releaseJob(job);
        const failure = storageFailure(error);
        this.update(job.jobId, {
          stage: 'interrupted',
          error: failure?.message ?? String(error),
          storageBlocked: failure || job.storageBlocked ? true : undefined,
        });
      }
      throw error;
    }
  }
  async start(track: Track, record = true): Promise<void> {
    const revision = this.batchRevision;
    if (this.repository) await this.initialize();
    if (revision !== this.batchRevision) return;
    const batch: DownloadJob[] = [];
    const completion = this.enqueue(track, batch);
    if (batch.length) {
      if (record) this.rememberChange('Add download').previous.set(batch[0].jobId, undefined);
      this.append(batch);
    }
    if (this.repository) await this.persistQueued(batch);
    this.pump();
    return completion;
  }
  async startSelection(tracks: Track[]): Promise<void> {
    const revision = this.batchRevision;
    if (this.repository) await this.initialize();
    if (revision !== this.batchRevision) return;
    const eligible = tracks.filter(
      (track) =>
        track.youtubeId &&
        !library.snapshot(track).downloaded &&
        !this.activeSources.has(track.youtubeId),
    );
    if (!eligible.length) return;
    const { changeId: group } = await library.batch(eligible, 'download');
    const selection = { undone: false };
    this.startingSelections.set(group, selection);
    try {
      await undo.refresh();
      if (revision !== this.batchRevision || selection.undone) return;
      await this.startMany(eligible, false, group);
    } finally {
      this.startingSelections.delete(group);
    }
  }
  async undoSelection<T>(group: string, undoChange: () => Promise<T>): Promise<T> {
    if (this.repository) await this.initialize();
    const selection = this.startingSelections.get(group);
    if (selection) selection.undone = true;
    const jobs = this.jobs.filter((job) => job.undoGroupId === group);
    try {
      return await this.withCancelledJobs(jobs, async () => {
        const result = await undoChange();
        if (jobs.length) this.jobs = this.jobs.filter((job) => job.undoGroupId !== group);
        return result;
      });
    } catch (error) {
      if (selection) selection.undone = false;
      throw error;
    }
  }
  private async withCancelledJobs<T>(jobs: DownloadJob[], mutation: () => Promise<T>): Promise<T> {
    if (!jobs.length) return mutation();
    // Cancelled rows are still needed for rollback until the catalogue transaction settles.
    for (const { jobId } of jobs) {
      this.pendingCancellations.set(jobId, (this.pendingCancellations.get(jobId) ?? 0) + 1);
      this.history.delete(jobId);
    }
    try {
      const pending = jobs.flatMap((job) => this.completions.get(job.jobId)?.promise ?? []);
      await Promise.all(jobs.map((job) => this.cancel(job.jobId, false)));
      await Promise.all(pending);
      return await mutation();
    } catch (error) {
      this.restoreInterruptedJobs(jobs);
      throw error;
    } finally {
      for (const { jobId } of jobs) {
        const left = this.pendingCancellations.get(jobId)! - 1;
        if (left) this.pendingCancellations.set(jobId, left);
        else this.pendingCancellations.delete(jobId);
        const current = this.index.get(jobId);
        if (current) this.indexHistory(current);
      }
      await this.persist().catch((failure) => toasts.show(failure));
    }
  }
  private restoreInterruptedJobs(jobs: DownloadJob[]): void {
    for (const job of jobs) {
      if (job.stage !== 'cancelled' && this.index.get(job.jobId)?.stage === 'cancelled')
        this.update(job.jobId, {
          stage: 'interrupted',
          percent: null,
          storageBlocked: job.storageBlocked,
          error: job.error,
        });
    }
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
    try {
      return await this.withCancelledJobs(jobs, async () => {
        const result = await mutation();
        for (const job of jobs) {
          if (this.index.get(job.jobId)?.stage === 'cancelled')
            this.update(job.jobId, { cancelledByChange: { id: result.changeId, at: Date.now() } });
        }
        return result;
      });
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
    const revision = this.batchRevision;
    if (this.repository) await this.initialize();
    let change: DownloadChange | undefined;
    for (
      let offset = 0;
      offset < tracks.length &&
      !change?.undone &&
      revision === this.batchRevision &&
      (!undoGroupId || !this.startingSelections.get(undoGroupId)?.undone);
      offset += 100
    ) {
      const batch: DownloadJob[] = [];
      for (const track of tracks.slice(offset, offset + 100))
        this.enqueue(track, batch, undoGroupId);
      if (batch.length) {
        if (record) {
          change ??= this.rememberChange('Download playlist');
          for (const job of batch) change.previous.set(job.jobId, undefined);
        }
        this.append(batch);
      }
      if (this.repository) await this.persistQueued(batch);
      this.pump();
      await new Promise((resolve) => setTimeout(resolve, 0));
    }
  }
  retry(jobId: string): void {
    const job = this.index.get(jobId);
    if (job?.storageBlocked && this.storagePaused) {
      void this.recoverStorage();
      return;
    }
    if (job && ['failed', 'cancelled', 'interrupted'].includes(job.stage)) {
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
      this.pendingCancellations.has(job.jobId) ||
      this.blockedSources.has(source) ||
      this.running.has(job.jobId) ||
      this.activeSources.has(source) ||
      [...(this.sources.get(source) ?? [])].some(
        (id) => id !== job.jobId && this.storageWaiting.has(id),
      )
    )
      return;
    if (library.snapshot(job.track).downloaded) {
      this.update(job.jobId, {
        stage: 'completed',
        percent: 100,
        error: undefined,
        storageBlocked: undefined,
      });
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
      error: job.storageBlocked ? job.error : undefined,
      filePath: undefined,
      undoGroupId: preserveGroup ? job.undoGroupId : undefined,
      cancelledByChange: undefined,
      networkRetries: 0,
      forbiddenRetries: job.stage === 'interrupted' ? job.forbiddenRetries : undefined,
      excludedProvider: job.stage === 'interrupted' ? job.excludedProvider : undefined,
      retryAt: undefined,
    });
    return promise;
  }
  private async restart(job: DownloadJob): Promise<void> {
    const revision = this.batchRevision;
    if (this.repository) await this.initialize();
    if (revision !== this.batchRevision || this.index.get(job.jobId) !== job) return;
    const promise = this.queueRetry(job);
    if (this.index.get(job.jobId) !== job) this.rememberChange('Retry download', [job]);
    if (this.repository) await this.persistQueued(promise ? [this.index.get(job.jobId)!] : []);
    this.pump();
    await promise;
  }
  clearHistory(): void {
    // Jobs retained for a catalogue undo are still recoverable until that change expires.
    if (!this.history.size) return;
    const order = this.order;
    const history = new Map([...this.history].map((id) => [id, this.index.get(id)!]));
    const positions = new Map<string, HistoryPosition>();
    if (this.repository) {
      for (const id of history.keys()) {
        const slot = {};
        positions.set(id, slot);
        this.historyPositions.set(id, slot);
      }
    }
    undo.record('Clear download history', async () => {
      for (const [id, slot] of positions) this.historyPositions.set(id, slot);
      await this.restoreChange(history, order);
      await this.persist();
    });
    this.jobs = this.jobs.filter((job) => !this.history.has(job.jobId));
    void this.persist().catch((error) => toasts.show(error));
  }
  private pump(): void {
    if (this.suspended || this.storagePaused || this.running.size) return;
    const delay = this.nextTransferAt - Date.now();
    if (delay > 0) {
      if (
        !this.transferTimer &&
        (this.waiting.size || this.automaticWaiting.size || this.forbiddenJobId)
      ) {
        this.transferTimer = setTimeout(() => {
          this.transferTimer = undefined;
          this.pump();
        }, delay);
      }
      return;
    }
    const scope = !this.checkingAutomatic && this.automaticScope !== 'off'
      ? this.automaticScope
      : undefined;
    if (this.forbiddenJobId && connectivity.online) {
      const job = this.index.get(this.forbiddenJobId)!;
      if ((!job.automatic || scope) && !this.blockedSources.has(job.track.youtubeId!)) {
        this.beginTransfer(job, job.automatic ? scope : undefined);
        return;
      }
    }
    this.pumpWaiting(this.waiting);
    if (scope) this.pumpWaiting(this.automaticWaiting, scope);
  }
  private pumpWaiting(waiting: Set<string>, scope?: AutomaticDownloadScope): void {
    if (this.running.size) return;
    let moved = 0;
    for (const id of waiting) {
      const job = this.index.get(id)!;
      // Any scheduler can wake this queue while its admission write is in flight.
      if (this.repository && this.dirty.has(id)) continue;
      if (this.blockedSources.has(job.track.youtubeId!)) continue;
      if (!connectivity.online) {
        this.update(id, { stage: 'waiting', error: 'Your device is offline.', retryAt: undefined });
        if (++moved >= 200) {
          setTimeout(() => this.pump(), 0);
          break;
        }
        continue;
      }
      this.beginTransfer(job, scope);
      break;
    }
  }
  private beginTransfer(job: DownloadJob, scope?: AutomaticDownloadScope): void {
    this.running.add(job.jobId);
    this.update(job.jobId, {
      stage: 'preparing',
      error: job.stage === 'cooldown' ? undefined : job.error,
    });
    void this.transfer(job, scope);
  }
  private async transfer(job: DownloadJob, automaticScope?: AutomaticDownloadScope): Promise<void> {
    const { jobId, track } = job;
    let unlisten: (() => void) | undefined;
    let acceptingProgress = true;
    let provider: DownloadProgress['provider'];
    try {
      // Commit queued/preparing identities before starting external work.
      if (this.repository) {
        try {
          await this.persist();
        } catch (error) {
          const failure = storageFailure(error);
          this.update(jobId, {
            stage: this.cancelled.has(jobId) ? 'cancelled' : 'interrupted',
            storageBlocked: failure ? true : undefined,
            error: failure?.message ?? String(error),
            percent: null,
          });
          return;
        }
      }
      if (this.storagePaused && !this.cancelled.has(jobId)) {
        this.update(jobId, { stage: 'interrupted', storageBlocked: true, percent: null });
        return;
      }
      unlisten = await listen<DownloadProgress>('download-progress', ({ payload }) => {
        if (!acceptingProgress || payload.jobId !== jobId) return;
        if (payload.provider) provider = payload.provider;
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
        ...(job.excludedProvider ? { excludedProvider: job.excludedProvider } : {}),
        undoGroupId: job.undoGroupId,
        automaticScope,
      });
      library.applyTrack(downloaded);
      this.storageDelay = 5000;
      this.update(jobId, {
        stage: 'completed',
        excludedProvider: undefined,
        track: downloaded,
        title: downloaded.title,
        percent: 100,
        filePath: downloaded.filePath,
        error: undefined,
        storageBlocked: undefined,
      });
      if (!automaticScope) await undo.refresh();
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      const cancelled = this.cancelled.has(jobId) || message.startsWith('Download cancelled');
      const continueAutomatic =
        automaticScope &&
        matchesDownloadScope(library.snapshot(track), this.automaticScope ?? 'off');
      const storage = storageFailure(e);
      const failure = sourceFailure(e);
      const forbidden = !cancelled && !storage && isForbiddenResponse(message);
      const waitForConnection = !cancelled && !storage && !forbidden && continueAutomatic && clientNetworkFailure(e);
      if (!cancelled && !waitForConnection) recordError('Downloads', e, track.youtubeId ?? jobId);
      if (!cancelled && !storage && !forbidden) connectivity.failed(e);
      const current = this.index.get(jobId);
      const retries = current?.networkRetries ?? 0;
      const forbiddenRetries = current?.forbiddenRetries ?? 0;
      if (forbidden) this.nextTransferAt = Date.now() + FORBIDDEN_COOLDOWN_MS;
      if (waitForConnection) {
        this.update(jobId, {
          stage: 'waiting',
          storageBlocked: undefined,
          error: 'Waiting for connection',
          retryAt: connectivity.online ? Date.now() + 30_000 : undefined,
          percent: null,
        });
      } else if (!cancelled && storage && (!automaticScope || continueAutomatic)) {
        this.update(jobId, {
          stage: 'interrupted',
          storageBlocked: true,
          error: message,
          retryAt: undefined,
          percent: null,
        });
      } else if (
        forbidden &&
        forbiddenRetries < MAX_FORBIDDEN_RETRIES &&
        (!automaticScope || continueAutomatic)
      ) {
        this.update(jobId, {
          stage: 'cooldown',
          percent: null,
          storageBlocked: undefined,
          error: 'The audio source returned HTTP 403. Retrying after a 60-second cooldown.',
          forbiddenRetries: forbiddenRetries + 1,
          excludedProvider: provider,
          forbiddenUntil: this.nextTransferAt,
        });
      } else if (
        !cancelled &&
        !forbidden &&
        failure.retryable &&
        retries < 3 &&
        (!automaticScope || continueAutomatic)
      ) {
        this.update(jobId, {
          stage: 'waiting',
          storageBlocked: undefined,
          error: failure.message,
          networkRetries: retries + 1,
          retryAt: Date.now() + [2000, 8000, 30_000][retries],
        });
      } else {
        const error =
          forbidden && forbiddenRetries >= MAX_FORBIDDEN_RETRIES
            ? 'The audio source still returns HTTP 403 after three retries. You can retry this download manually.'
            : failure.message;
        if (!cancelled) toasts.show(error, 'error', undefined, false);
        this.update(jobId, {
          stage: cancelled ? 'cancelled' : 'failed',
          storageBlocked: undefined,
          error,
          forbiddenUntil: forbidden ? this.nextTransferAt : undefined,
          retryAt: undefined,
        });
      }
    } finally {
      acceptingProgress = false;
      this.progress.delete(jobId);
      if (unlisten) {
        void releaseListener(unlisten, (error) => recordError('Downloads', error, 'Stop progress'));
      }
      this.started.delete(jobId);
      this.cancelled.delete(jobId);
      this.running.delete(jobId);
      if (!['waiting', 'cooldown'].includes(this.index.get(jobId)?.stage ?? ''))
        this.releaseJob(job);
      // Retention is indexed too: no queue-wide scan after every completed transfer.
      const dropped = new Set<string>();
      while (this.history.size > 200 || (dropped.size > 0 && this.history.size > 100)) {
        const id = this.history.values().next().value!;
        this.drop(id);
        dropped.add(id);
      }
      if (dropped.size) this.order = this.order.filter((id) => !dropped.has(id));
      await this.persist().catch((error) => {
        if (!storageFailure(error))
          toasts.show(`Could not save the download queue: ${String(error)}`);
      });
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
      void this.persist().catch((error) => {
        if (!storageFailure(error))
          toasts.show(`Could not save the download queue: ${String(error)}`);
      });
    }, 1000);
  }
  private cancelTransfer(job: DownloadJob, pending: Promise<void>[]): void {
    const { jobId } = job;
    if (!this.running.has(jobId)) {
      this.update(jobId, { stage: 'cancelled', storageBlocked: undefined });
      this.releaseJob(job);
      return;
    }
    this.cancelled.add(jobId);
    this.update(jobId, { stage: 'cancelling' });
    if (this.started.has(jobId)) pending.push(this.sendCancel(jobId));
  }
  async cancel(jobId: string, record = true): Promise<void> {
    const job = this.index.get(jobId);
    if (!job || (this.terminal(job) && job.stage !== 'interrupted')) return;
    if (record) this.rememberChange('Cancel download', [job]);
    const pending: Promise<void>[] = [];
    this.cancelTransfer(job, pending);
    if (this.running.has(jobId)) await Promise.all(pending);
    else await this.persist().catch((error) => toasts.show(error));
  }
  async cancelAll(): Promise<void> {
    const jobs = this.jobs.filter((job) =>
      !this.terminal(job) || (job.stage === 'interrupted' && job.storageBlocked),
    );
    if (jobs.length) this.rememberChange('Cancel all downloads', jobs);
    this.batchRevision++;
    this.automaticRevision++;
    this.checkingAutomatic = false;
    this.automaticRescan = false;
    this.suspended = true;
    try {
      const cancellations: Promise<void>[] = [];
      for (const job of jobs) this.cancelTransfer(job, cancellations);
      await Promise.all(cancellations);
      await this.persist().catch((error) => toasts.show(error));
    } finally {
      this.suspended = false;
      this.pump();
    }
  }
  get canCancel(): boolean {
    return this.activeCount > 0 || this.storageWaiting.size > 0;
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
