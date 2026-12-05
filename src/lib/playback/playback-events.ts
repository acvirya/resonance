import type { Track } from '$lib/types/music';
import type { Action, EventHistory } from '$lib/events/history';

export type PlaybackTrigger =
  | 'direct_play'
  | 'next'
  | 'previous'
  | 'repeat'
  | 'up_next'
  | 'session_restore'
  | 'playlist'
  | 'queue'
  | 'retry';
export type SkipReason =
  | 'direct_play'
  | 'manual_next'
  | 'previous'
  | 'queue_removed'
  | 'offline_unavailable'
  | 'source_unavailable'
  | 'playback_error';
export type QueueSource =
  'direct_play' | 'queue_next' | 'queue_last' | 'playlist' | 'up_next' | 'undo';
type EndReason = 'completed' | 'skipped' | 'stopped' | 'error';
export type PlaybackSample = { position: number; playedMs: number; duration?: number };

export function milliseconds(seconds: number): number {
  return Number.isFinite(seconds) ? Math.max(0, Math.round(seconds * 1000)) : 0;
}

export function queueIds(queueId: string, track: Track) {
  return { queueId, queueEntryId: track.queueEntryId ?? null, youtubeId: track.youtubeId ?? null };
}

export class PlaybackEvents {
  private active: (ReturnType<typeof queueIds> & { playbackSessionId: string }) | null = null;
  private skipped = new WeakMap<Action, Set<string>>();

  constructor(readonly history: EventHistory) {}

  get sessionId(): string | undefined {
    return this.active?.playbackSessionId;
  }

  start(
    action: Action,
    queueId: string,
    track: Track,
    sample: PlaybackSample,
    trigger: PlaybackTrigger,
  ) {
    this.active = { ...queueIds(queueId, track), playbackSessionId: crypto.randomUUID() };
    const duration = sample.duration || track.duration;
    action.record('playback_start', {
      ...this.active,
      startPositionMs: milliseconds(sample.position),
      durationMs:
        duration && Number.isFinite(duration) && duration > 0 ? milliseconds(duration) : null,
      trigger,
    });
  }

  end(action: Action, sample: PlaybackSample, reason: EndReason) {
    if (!this.active) return;
    action.record('playback_end', {
      ...this.active,
      endPositionMs: milliseconds(sample.position),
      playedMs: sample.playedMs,
      reason,
    });
    this.active = null;
  }

  skip(action: Action, queueId: string, track: Track, reason: SkipReason, position?: number) {
    const ids = queueIds(queueId, track);
    const key = ids.queueEntryId ?? ids.youtubeId;
    if (!key) return;
    let seen = this.skipped.get(action);
    if (!seen) {
      seen = new Set();
      this.skipped.set(action, seen);
    }
    if (seen.has(key)) return;
    seen.add(key);
    const session = this.active?.queueEntryId === ids.queueEntryId ? this.active : null;
    action.record(
      'playback_skip',
      {
        ...(session ?? ids),
        playbackSessionId: session?.playbackSessionId ?? null,
        positionMs: position === undefined ? null : milliseconds(position),
        reason,
      },
      reason === 'offline_unavailable' ||
        reason === 'source_unavailable' ||
        reason === 'playback_error'
        ? 'automatic'
        : undefined,
    );
  }

  seek(action: Action, queueId: string, track: Track, from: number, to: number) {
    const fromPositionMs = milliseconds(from);
    const toPositionMs = milliseconds(to);
    if (fromPositionMs === toPositionMs) return;
    const ids = queueIds(queueId, track);
    const session = this.active?.queueEntryId === ids.queueEntryId ? this.active : null;
    action.record('playback_seek', {
      ...(session ?? ids),
      playbackSessionId: session?.playbackSessionId ?? null,
      fromPositionMs,
      toPositionMs,
    });
  }
}
