import { invoke } from '@tauri-apps/api/core';
import { isPlayable } from '$lib/services/tracks';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { recommendationPreferences } from '$lib/recommendation/settings.svelte';
import type { Track } from '$lib/types/music';

type RadioPage = { tracks: Track[]; continuation: string | null };
type FetchPage = (youtubeId: string, continuation: string | null) => Promise<RadioPage>;
type Phase = 'idle' | 'loading' | 'ready' | 'empty' | 'error';
type LocalPage = { tracks: Track[]; reason: string | null };
type FetchLocal = (seed: string, excluded: string[], online: boolean) => Promise<LocalPage>;
type LocalSession = {
  seed: string;
  recent: Set<string>;
  promoted: Set<string>;
  lastPlayed: string | null;
  nextSeed: string | null;
  requestedSeed: string | null;
  buffer: LocalPage | null;
  pending: Promise<void> | null;
  publish: boolean;
};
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
  mode = $state<'offline' | 'radio'>('radio');
  offlineEnabled = $state(false);
  reason = $state<string | null>(null);
  private local: LocalSession | null = null;
  private lastActive: string | null = null;
  private range = '';
  private session: Session | null = null;
  private pending: Promise<void> | null = null;
  private backlog: Track[] = [];
  private queued = new Set<string>();

  constructor(
    private readonly fetchPage: FetchPage = (youtubeId, continuation) =>
      invoke('online_radio', { youtubeId, continuation }),
    private readonly fetchLocal: FetchLocal = (seed, excluded, online) =>
      invoke('recommendation_local', { seed, excluded, online }),
  ) {}

  get seedId(): string | null {
    return this.mode === 'offline' ? this.local?.seed ?? null : this.session?.initialId ?? null;
  }

  connect(): () => void {
    const unsubscribe = connectivity.subscribe(() => {
      if (this.mode === 'offline') this.refreshLocal();
      else if (connectivity.online) this.retry();
    });
    const unsubscribePrefs = recommendationPreferences.connect((settings) => {
      this.configureOffline(settings.offlineEnabled, settings.arousalBelow, settings.arousalAbove);
    });
    void recommendationPreferences.load().catch(() => {});
    return () => {
      unsubscribe();
      unsubscribePrefs();
      this.reset(null);
    };
  }

  configureOffline(enabled: boolean, below: number, above: number): void {
    const range = `${below}:${above}`;
    const changed = this.range !== range;
    this.range = range;
    this.offlineEnabled = enabled;
    if (!enabled && this.mode === 'offline') this.setMode('radio');
    else if (changed && this.mode === 'offline') this.startLocal(this.lastActive);
  }

  setMode(mode: 'offline' | 'radio', active?: Track | null): void {
    if (mode === this.mode || (mode === 'offline' && !this.offlineEnabled)) return;
    if (active !== undefined) this.lastActive = active?.youtubeId ?? null;
    const id = this.lastActive;
    this.mode = mode;
    this.session?.abort.abort();
    this.session = null;
    this.local = null;
    if (mode === 'offline') this.startLocal(id);
    else this.reset(id);
  }

  reset(youtubeId: string | null): void {
    if (!youtubeId) this.lastActive = null;
    if (this.mode === 'offline') {
      this.startLocal(youtubeId ? this.lastActive : null);
      return;
    }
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
    this.reason = null;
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
    if (this.mode === 'radio') this.refill();
  }

  refreshTracks(project: (track: Track) => Track): void {
    const updated = this.suggestions.map(project);
    if (updated.some((track, i) => track !== this.suggestions[i])) this.suggestions = updated;
    this.backlog = this.backlog.map(project);
  }

  take(track: Track): Track | undefined {
    const index = this.suggestions.findIndex((item) => item.youtubeId === track.youtubeId);
    if (index < 0 || (!this.session && !this.local)) return undefined;
    const picked = this.suggestions[index];
    this.suggestions = this.suggestions.filter((_, i) => i !== index);
    this.queued.add(picked.youtubeId!);
    if (this.mode === 'offline' && this.local) {
      this.local.promoted.add(picked.youtubeId!);
    } else if (this.session) {
      remember(this.session.promoted, picked.youtubeId!, 128);
      this.refill();
    }
    return picked;
  }

  recordPlayed(track: Track): void {
    if (!isPlayable(track)) return;
    this.lastActive = track.youtubeId!;
    if (this.mode === 'offline') {
      if (!this.local) this.startLocal(this.lastActive);
      const local = this.local;
      if (local?.promoted.has(this.lastActive)) local.lastPlayed = this.lastActive;
      return;
    }
    const session = this.session;
    if (!session?.promoted.delete(track.youtubeId!)) return;
    session.lastPlayed = track.youtubeId!;
    this.refill();
  }

  retry(): void {
    if (this.mode === 'offline') {
      this.startLocal(this.lastActive);
      return;
    }
    if (this.session) this.session.failed = false;
    this.refill();
  }

  async waitForNext(): Promise<void> {
    if (this.mode === 'offline') {
      const pending = this.local?.pending;
      if (!pending || this.suggestions.length) return;
      let timer: ReturnType<typeof setTimeout> | undefined;
      try {
        await Promise.race([pending, new Promise<void>((resolve) => { timer = setTimeout(resolve, END_WAIT_MS); })]);
      } finally {
        clearTimeout(timer);
      }
      return;
    }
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

  /** Prepare the next batch from the last actually played suggestion. */
  prepareLocal(track: Track | null, release: boolean): void {
    const local = this.local;
    if (this.mode !== 'offline' || !local || this.suggestions.length) return;
    if (release) {
      local.publish = true;
      if (track?.youtubeId) local.promoted.delete(track.youtubeId);
    }
    const seed = local.lastPlayed;
    if (!seed || (seed === local.requestedSeed && !local.buffer)) return;
    if (local.pending) return;
    if (local.buffer && local.nextSeed === seed) {
      if (release) this.applyLocal(local, local.buffer, seed);
    } else {
      this.requestLocal(local, seed);
    }
  }

  refreshLocal(): void {
    if (this.mode !== 'offline') return;
    for (const track of this.suggestions) {
      if (track.youtubeId) this.local?.recent.delete(track.youtubeId);
    }
    if (this.local || this.lastActive) this.startLocal(this.lastActive);
  }

  private startLocal(id: string | null): void {
    const previous = this.local;
    this.local = id ? {
      seed: id, recent: previous?.recent ?? new Set([id]), promoted: new Set(),
      lastPlayed: null, nextSeed: null, requestedSeed: null, buffer: null,
      pending: null, publish: true,
    } : null;
    this.suggestions = [];
    this.reason = null;
    this.phase = 'idle';
    if (this.local) this.requestLocal(this.local, id!);
  }

  private requestLocal(session: LocalSession, seed: string): void {
    const excluded = [...new Set([...this.queued, ...session.recent])];
    session.requestedSeed = seed;
    session.nextSeed = seed;
    session.buffer = null;
    this.phase = 'loading';
    session.pending = this.fetchLocal(seed, excluded, connectivity.online).then((response) => {
      if (session !== this.local || this.mode !== 'offline') return;
      if (session.lastPlayed && session.lastPlayed !== seed) return;
      if (session.publish) this.applyLocal(session, response, seed);
      else session.buffer = response;
    }).catch(() => {
      if (session === this.local) this.phase = 'error';
    }).finally(() => {
      session.pending = null;
      if (session === this.local && session.lastPlayed && session.lastPlayed !== seed)
        this.prepareLocal(null, session.publish);
    });
  }

  private applyLocal(session: LocalSession, response: LocalPage, seed: string): void {
    const accepted: Track[] = [];
    for (const track of response.tracks) {
      if (!isPlayable(track) || this.queued.has(track.youtubeId!) || session.recent.has(track.youtubeId!)) continue;
      remember(session.recent, track.youtubeId!, 1_024);
      accepted.push(track);
    }
    session.seed = seed;
    session.publish = false;
    session.buffer = null;
    session.lastPlayed = null;
    session.promoted.clear();
    this.suggestions = accepted;
    this.reason = response.reason ?? (accepted.length ? null : 'noCandidates');
    this.phase = accepted.length ? 'ready' : 'empty';
  }

  private refill(): void {
    if (this.mode !== 'radio') return;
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
