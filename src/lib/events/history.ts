import { invoke, isTauri } from '@tauri-apps/api/core';

export type EventOrigin = 'user' | 'automatic' | 'cascade' | 'undo' | 'bootstrap';
export type EventKind =
  | 'playback_start'
  | 'playback_end'
  | 'playback_skip'
  | 'queue_reset'
  | 'queue_add'
  | 'queue_remove'
  | 'queue_reorder'
  | 'queue_repeat_toggle'
  | 'queue_shuffle_toggle'
  | 'collection_add'
  | 'collection_remove'
  | 'favorite_add'
  | 'favorite_remove'
  | 'playlist_add'
  | 'playlist_remove';

export interface EventAction {
  actionId: string;
  label: string;
  origin: EventOrigin;
  occurredAt: number;
  lastSequence: number;
  eventCount: number;
}

export interface HistoryEvent {
  sequence: number;
  sourceDevice?: string;
  sourceSequence?: number;
  eventId: string;
  actionId: string;
  eventType: EventKind | 'playback_seek';
  origin: EventOrigin;
  occurredAt: number;
  schemaVersion: number;
  payload: Record<string, string | number | boolean | null>;
}

type Draft = Omit<HistoryEvent, 'sequence' | 'schemaVersion' | 'eventType'> & {
  eventType: EventKind;
  label: string;
  actionOrigin: EventOrigin;
};

export interface Action {
  record(kind: EventKind, payload: HistoryEvent['payload'], origin?: EventOrigin): void;
}

export class EventHistory {
  private pending: Draft[] = [];
  private timer: ReturnType<typeof setTimeout> | undefined;
  private writing: Promise<void> | undefined;
  private delay = 0;

  constructor(private readonly write?: (events: Draft[]) => Promise<void>) {}

  action(label: string, origin: EventOrigin = 'user'): Action {
    const actionId = crypto.randomUUID();
    return {
      record: (eventType, payload, eventOrigin = origin) => {
        if (!this.write) return;
        this.pending.push({
          eventId: crypto.randomUUID(),
          actionId,
          label,
          origin: eventOrigin,
          actionOrigin: origin,
          eventType,
          occurredAt: Date.now(),
          payload,
        });
        this.schedule();
      },
    };
  }

  private schedule() {
    if (this.timer || this.writing) return;
    this.timer = setTimeout(() => {
      this.timer = undefined;
      void this.flush().catch(() => {});
    }, this.delay);
  }

  flush(): Promise<void> {
    if (this.writing) return this.writing;
    if (!this.pending.length) return Promise.resolve();
    this.writing = Promise.resolve().then(() => this.drain());
    return this.writing;
  }

  private async drain() {
    try {
      while (this.pending.length && this.write) {
        const batch = this.pending.slice(0, 512);
        await this.write(batch);
        this.pending.splice(0, batch.length);
        this.delay = 0;
        if (this.pending.length) await new Promise((resolve) => setTimeout(resolve, 0));
      }
    } catch (error) {
      this.delay = Math.min(this.delay ? this.delay * 2 : 1_000, 30_000);
      throw error;
    } finally {
      this.writing = undefined;
      if (this.pending.length) this.schedule();
    }
  }
}

const native = typeof window !== 'undefined' && typeof isTauri === 'function' && isTauri();
let ready: Promise<void> | undefined;
function rendererReady(): Promise<void> {
  return (ready ??= invoke<void>('events_renderer_started').catch((error) => {
    ready = undefined;
    throw error;
  }));
}
export const eventHistory = new EventHistory(
  native
    ? async (events) => {
        await rendererReady();
        const rejected = await invoke<number[]>('events_append', { events });
        if (rejected?.length) {
          console.warn('Events Log rejected invalid drafts', rejected.map((index) => events[index]?.eventType));
        }
      }
    : undefined,
);

export function initializeEventHistory() {
  if (native) void rendererReady().catch(() => {});
}

let checkpointTail = Promise.resolve();
export function checkpointHistory(sessionId: string, positionMs: number, playedMs: number) {
  if (!native) return Promise.resolve();
  checkpointTail = checkpointTail.then(async () => {
    await eventHistory.flush();
    await invoke('events_checkpoint', { sessionId, positionMs, playedMs });
  }).catch(() => {
    // Subsequent checkpoints can retry after a transient write failure.
  });
  return checkpointTail;
}
