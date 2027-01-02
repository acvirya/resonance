import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { recordError } from '$lib/services/error-log';
import { subscribeWithRetry } from '$lib/services/subscribe-with-retry';

export const slotLabels = {
  playback: 'YouTube / 1A ? Playback & Prebuffer',
  explicit: 'YouTube / 1B ? Explicit User Request',
  youtubeAutomatic: 'YouTube / 2 ? Auto-Request',
  others: '3 ? Others',
} as const;

export interface Task {
  slot: keyof typeof slotLabels | null;
  parentId: number | null;
  lastWait: string | null;
  waitMs: number;
  elapsedMs: number;
  id: number;
  kind: string;
  state: string;
  reason: string | null;
  percent: number | null;
  tracksCompleted?: number;
  startedAt: number;
}

interface Snapshot {
  revision: number;
  active: Task[];
}

export class TaskStore {
  private snapshot = $state.raw<Snapshot>({ revision: -1, active: [] });

  get revision() { return this.snapshot.revision; }

  get active(): readonly Task[] {
    const order = Object.keys(slotLabels);
    const rank = (task: Task) => task.slot ? order.indexOf(task.slot) : order.length;
    return this.snapshot.active.toSorted((a, b) => rank(a) - rank(b));
  }

  isRunning(kind: string) {
    return this.active.some(task => task.kind === kind && task.state === 'running');
  }

  connect() {
    let disposed = false;
    let pending = false;
    let requested = 0;
    let retry: ReturnType<typeof setTimeout> | undefined;
    let failures = 0;
    const delays = [1000, 3000, 10_000];

    const refresh = async (revision: number) => {
      if (revision > requested) failures = 0;
      requested = Math.max(requested, revision);
      if (disposed || pending || requested <= this.snapshot.revision) return;
      clearTimeout(retry);
      pending = true;
      const target = requested;
      try {
        const snapshot = await invoke<Snapshot>('task_snapshot');
        failures = 0;
        if (!disposed && snapshot.revision > this.snapshot.revision) this.snapshot = snapshot;
      } catch (error) {
        if (disposed) return;
        if (!failures) recordError('Task status', error);
        // The final event may be the one that unlocks sync. Retry just the
        // failed read, with a bounded delay and no polling after success.
        if (requested === target && failures < delays.length) {
          retry = setTimeout(() => void refresh(requested), delays[failures++]);
        }
      } finally {
        pending = false;
      }
      // A newer event supersedes a pending retry.
      if (requested > target) void refresh(requested);
    };

    const stop = subscribeWithRetry(
      () => listen<number>('tasks-changed', (event) => void refresh(event.payload)),
      { onReady: () => void refresh(0), onError: (error) => recordError('Task status', error) },
    );

    return () => {
      disposed = true;
      clearTimeout(retry);
      stop();
      this.snapshot = { revision: -1, active: [] };
    };
  }
}

export const tasks = new TaskStore();
