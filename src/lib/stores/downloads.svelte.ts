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
  error?: string;
  filePath?: string;
}
export class DownloadStore {
  jobs = $state.raw<DownloadJob[]>([]);
  private started = new Set<string>();
  private cancelled = new Set<string>();
  private update(id: string, changes: Partial<DownloadJob>): void {
    this.jobs = this.jobs.map((job) => (job.jobId === id ? { ...job, ...changes } : job));
  }
  async start(track: Track): Promise<void> {
    if (!track.youtubeId || library.snapshot(track).downloaded === true) return;
    const jobId = crypto.randomUUID();
    const active = this.jobs.filter(
      (job) => !['completed', 'cancelled', 'failed'].includes(job.stage),
    );
    const history = this.jobs
      .filter((job) => ['completed', 'cancelled', 'failed'].includes(job.stage))
      .slice(0, 99);
    this.jobs = [
      { jobId, title: track.title, percent: null, stage: 'queued' },
      ...active,
      ...history,
    ];
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await listen<Progress>('download-progress', ({ payload }) => {
        if (payload.jobId === jobId) this.update(jobId, payload);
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
      if (!String(e).includes('dibatalkan')) toasts.show(e);
      this.update(jobId, {
        stage: String(e).includes('dibatalkan') ? 'cancelled' : 'failed',
        error: String(e),
      });
    } finally {
      unlisten?.();
      this.started.delete(jobId);
      this.cancelled.delete(jobId);
    }
  }
  async cancel(jobId: string): Promise<void> {
    this.cancelled.add(jobId);
    if (!this.started.has(jobId)) return;
    try {
      await invoke('cancel_download', { jobId });
    } catch (e) {
      if (!String(e).includes('dibatalkan')) toasts.show(e);
      this.update(jobId, { error: String(e) });
    }
  }
}
export const downloads = new DownloadStore();
