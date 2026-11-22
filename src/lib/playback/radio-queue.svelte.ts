import { invoke } from '@tauri-apps/api/core';
import { isPlayable } from '$lib/services/tracks';
import { connectivity } from '$lib/stores/connectivity.svelte';
import type { Track } from '$lib/types/music';

type RadioPage = { tracks: Track[]; continuation: string | null };
type FetchPage = (youtubeId: string, continuation: string | null) => Promise<RadioPage>;
type Phase = 'idle' | 'loading' | 'ready' | 'empty' | 'error';
type Session = {
  initialId: string;
  youtubeId: string;
  continuation: string | null;
  cursors: Set<string>;
  recent: Set<string>;
  promoted: Set<string>;
  lastPlayed: string | null;
  noProgress: number;
  exhausted: boolean;
  failed: boolean;
  abort: AbortController;
};

const VISIBLE_TRACKS = 10;
const REFILL_BELOW = 3;
const MAX_EMPTY_PAGES = 3;
const END_WAIT_MS = 2_000;

function remember(set: Set<string>, value: string, limit: number): void {
  set.delete(value);
  set.add(value);
  if (set.size > limit) set.delete(set.values().next().value!);
}

/** Ephemeral suggestions. Playback owns the queue entries created when they are played. */
export class RadioQueue {
  suggestions = $state.raw<Track[]>([]);
  phase = $state<Phase>('idle');
  private session: Session | null = null;
  private pending: Promise<void> | null = null;
  private backlog: Track[] = [];
  private queued = new Set<string>();

  constructor(
    private readonly fetchPage: FetchPage = (youtubeId, continuation) =>
      invoke('online_radio', { youtubeId, continuation }),
  ) {}

  get seedId(): string | null {
    return this.session?.initialId ?? null;
  }

  connect(): () => void {
    const unsubscribe = connectivity.subscribe(() => {
      if (connectivity.online) this.retry();
    });
    return () => {
      unsubscribe();
      this.reset(null);
    };
  }

  reset(youtubeId: string | null): void {
    this.session?.abort.abort();
    this.session = youtubeId
      ? {
          initialId: youtubeId,
          youtubeId,
          continuation: null,
          cursors: new Set(),
          recent: new Set([youtubeId]),
          promoted: new Set(),
          lastPlayed: null,
          noProgress: 0,
          exhausted: false,
          failed: false,
          abort: new AbortController(),
        }
      : null;
    this.backlog = [];
    this.suggestions = [];
    this.phase = 'idle';
    this.refill();
  }

  updateQueue(tracks: readonly Track[]): void {
    this.queued.clear();
    for (const track of tracks) {
      if (isPlayable(track)) this.queued.add(track.youtubeId!);
    }
    const unqueued = (track: Track) => !this.queued.has(track.youtubeId!);
    const remaining = this.suggestions.filter(unqueued);
    if (remaining.length !== this.suggestions.length) this.suggestions = remaining;
    this.backlog = this.backlog.filter(unqueued);
    this.refill();
  }

  refreshTracks(project: (track: Track) => Track): void {
    const updated = this.suggestions.map(project);
    if (updated.some((track, i) => track !== this.suggestions[i])) this.suggestions = updated;
    this.backlog = this.backlog.map(project);
  }

  take(track: Track): Track | undefined {
    const index = this.suggestions.findIndex((item) => item.youtubeId === track.youtubeId);
    if (index < 0 || !this.session) return undefined;
    const picked = this.suggestions[index];
    this.suggestions = this.suggestions.filter((_, i) => i !== index);
    this.queued.add(picked.youtubeId!);
    remember(this.session.promoted, picked.youtubeId!, 128);
    this.refill();
    return picked;
  }

  recordPlayed(track: Track): void {
    const session = this.session;
    if (!session?.promoted.delete(track.youtubeId!)) return;
    session.lastPlayed = track.youtubeId!;
    this.refill();
  }

  retry(): void {
    if (this.session) this.session.failed = false;
    this.refill();
  }

  async waitForNext(): Promise<void> {
    const signal = this.session?.abort.signal;
    if (!signal || !this.pending || this.suggestions.length) return;
    // Give the metadata request a short head start at the end of a very short track.
    await new Promise<void>((resolve) => {
      let settled = false;
      const done = () => {
        settled = true;
        clearTimeout(timer);
        signal.removeEventListener('abort', done);
        resolve();
      };
      const check = () => {
        if (settled) return;
        if (this.pending && !this.suggestions.length) void this.pending.then(check);
        else done();
      };
      const timer = setTimeout(done, END_WAIT_MS);
      signal.addEventListener('abort', done, { once: true });
      check();
    });
  }

  private refill(): void {
    const session = this.session;
    if (!session) return;
    if (this.backlog.length && this.suggestions.length < VISIBLE_TRACKS) {
      this.suggestions = [
        ...this.suggestions,
        ...this.backlog.splice(0, VISIBLE_TRACKS - this.suggestions.length),
      ];
    }
    if (session.exhausted && session.lastPlayed && session.lastPlayed !== session.youtubeId) {
      session.youtubeId = session.lastPlayed;
      session.continuation = null;
      session.cursors.clear();
      session.noProgress = 0;
      session.exhausted = false;
    }
    if (
      this.pending ||
      !connectivity.online ||
      session.failed ||
      session.exhausted ||
      this.suggestions.length >= REFILL_BELOW
    ) {
      this.phase = this.suggestions.length
        ? 'ready'
        : session.failed
          ? 'error'
          : session.exhausted
            ? 'empty'
            : this.pending
              ? 'loading'
              : 'idle';
      return;
    }
    this.phase = this.suggestions.length ? 'ready' : 'loading';
    this.pending = this.loadPage(session).finally(() => {
      this.pending = null;
      // A queue replacement can discard a response, but only one IPC request runs at a time.
      this.refill();
    });
  }

  private async loadPage(session: Session): Promise<void> {
    try {
      const page = await this.fetchPage(session.youtubeId, session.continuation);
      if (session !== this.session) return;
      if (!Array.isArray(page?.tracks)) throw new Error('Invalid radio page');
      for (const track of page.tracks) {
        if (
          !isPlayable(track) ||
          this.queued.has(track.youtubeId!) ||
          session.recent.has(track.youtubeId!)
        )
          continue;
        remember(session.recent, track.youtubeId!, 1_024);
        this.backlog.push(track);
      }
      session.noProgress = this.backlog.length ? 0 : session.noProgress + 1;
      const token = page.continuation;
      session.exhausted =
        !token || session.cursors.has(token) || session.noProgress >= MAX_EMPTY_PAGES;
      session.continuation = token;
      if (token) remember(session.cursors, token, 32);
    } catch {
      if (session === this.session) session.failed = true;
    }
  }
}
