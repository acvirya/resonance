import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { recordError } from '$lib/services/error-log';
import { subscribeWithRetry } from '$lib/services/subscribe-with-retry';

export interface Task {
  parentId: number | null;
  lastWait: string | null;
  waitMs: number;
  elapsedMs: number;
  id: number;
  kind: string;
  state: string;
  reason: string | null;
  percent: number | null;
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
    return this.snapshot.active;
  }

  isRunning(kind: string) {
    return this.active.some(task => task.kind === kind && task.state === 'running');
  }

  connect() {
    let disposed = false;
    let pending = false;
    let requested = 0;

    const refresh = async (revision: number) => {
      requested = Math.max(requested, revision);
      if (disposed || pending || requested <= this.snapshot.revision) return;
      pending = true;
      const target = requested;
      try {
        const snapshot = await invoke<Snapshot>('task_snapshot');
        if (!disposed && snapshot.revision > this.snapshot.revision) this.snapshot = snapshot;
      } catch (error) {
        recordError('Task status', error);
      } finally {
        pending = false;
      }
      // Only a newer notification warrants another read, even if this one failed.
      if (requested > target) void refresh(requested);
    };

    const stop = subscribeWithRetry(
      () => listen<number>('tasks-changed', (event) => void refresh(event.payload)),
      { onReady: () => void refresh(0), onError: (error) => recordError('Task status', error) },
    );

    return () => {
      disposed = true;
      stop();
      this.snapshot = { revision: -1, active: [] };
    };
  }
}

export const tasks = new TaskStore();
