import { invoke } from '@tauri-apps/api/core';
import { isPlayable } from '$lib/services/tracks';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { recommendationPreferences } from '$lib/recommendation/settings.svelte';
import { eligibleLocalCandidateIds } from '$lib/recommendation/local-candidates';
import type { Track } from '$lib/types/music';
import {
  RADIO_CURSOR_LIMIT, RADIO_MAX_EMPTY_PAGES, RADIO_PROMOTED_LIMIT, RADIO_RECENT_LIMIT, RADIO_VISIBLE_TRACKS,
  type RadioSnapshot,
} from './radio-session';

type RadioPage = { tracks: Track[]; continuation: string | null };
type FetchPage = (youtubeId: string, continuation: string | null) => Promise<RadioPage>;
type Phase = 'idle' | 'loading' | 'ready' | 'empty' | 'error';
type LocalPage = { tracks: Track[]; reason: string | null };
type LocalBatch = LocalPage & { online: boolean };
type FetchLocal = (seed: string, excluded: string[], online: boolean, batchId: string) => Promise<LocalPage>;
type LocalSession = {
  seed: string;
  recent: Set<string>;
  promoted: Set<string>;
  lastPlayed: string | null;
  nextSeed: string | null;
  requestedSeed: string | null;
  batchId?: string;
  batchOnline?: boolean;
  buffer: LocalBatch | null;
  pending: Promise<void> | null;
  removedDuringRequest: Set<string>;
  excludedDuringRequest?: Set<string>;
  publish: boolean;
  abort: AbortController;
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

const REFILL_BELOW = 3;
const END_WAIT_MS = 2_000;

function remember(set: Set<string>, value: string, limit: number): void {
  set.delete(value);
  set.add(value);
  if (set.size > limit) set.delete(set.values().next().value!);
}

/** Playback owns the queue entries created when suggestions are played. */
export class RadioQueue {
  suggestions = $state.raw<Track[]>([]);
  phase = $state<Phase>('idle');
  mode = $state<'offline' | 'radio'>('radio');
  offlineEnabled = $state(false);
  reason = $state<string | null>(null);
  revision = $state(0);
  private local: LocalSession | null = null;
  private localRequest: Promise<LocalPage | null> | null = null;
  private lastActive: string | null = null;
  private range = '';
  private session: Session | null = null;
  private pending: Promise<void> | null = null;
  private backlog: Track[] = [];
  private queued = new Set<string>();

  constructor(
    private readonly fetchPage: FetchPage = (youtubeId, continuation) =>
      invoke('online_radio', { youtubeId, continuation, upcoming: true }),
    private readonly fetchLocal: FetchLocal = (seed, excluded, online, batchId) =>
      invoke('recommendation_local', { seed, excluded, online, batchId }),
  ) {}

  get seedId(): string | null {
    return this.mode === 'offline' ? this.local?.seed ?? null : this.session?.initialId ?? null;
  }

  snapshot(): RadioSnapshot | undefined {
    const session = this.session;
    const local = this.local;
    const state = this.mode === 'offline' ? local : session;
    const seed = this.seedId;
    if (!seed || !state) return;
    const common = {
      seed, suggestions: this.suggestions, recent: [...state.recent],
      promoted: [...state.promoted], lastPlayed: state.lastPlayed,
    };
    if (this.mode === 'offline') return { ...common, mode: 'offline', batchOnline: local?.batchOnline };
    if (session) return {
      ...common, mode: 'radio', youtubeId: session.youtubeId, backlog: [...this.backlog],
      continuation: session.continuation, cursors: [...session.cursors],
      exhausted: session.exhausted, noProgress: session.noProgress,
    };
  }

  restore(saved: RadioSnapshot, current: Track | null): void {
    const active = current?.youtubeId ?? saved.seed;
    if (saved.mode === 'offline' && !this.offlineEnabled) {
      this.reset(active);
      return;
    }
    this.lastActive = active;
    this.mode = saved.mode;
    this.session?.abort.abort();
    this.local?.abort.abort();
    this.session = null;
    this.local = null;
    this.backlog = [];
    this.reason = null;
    const remaining = (track: Track) => !this.queued.has(track.youtubeId!);
    this.suggestions = saved.suggestions.filter(remaining);
    const recent = new Set([saved.seed, ...saved.recent]);
    const promoted = new Set(saved.promoted);
    if (saved.mode === 'radio') {
      this.session = {
        initialId: saved.seed, youtubeId: saved.youtubeId, continuation: saved.continuation,
        cursors: new Set(saved.cursors), recent, promoted, lastPlayed: saved.lastPlayed,
        noProgress: saved.noProgress, exhausted: saved.exhausted, failed: false,
        abort: new AbortController(),
      };
      this.backlog = saved.backlog.filter(remaining);
      this.refill();
    } else {
      const shouldFetch = !this.suggestions.length && !saved.lastPlayed && !promoted.size;
      this.local = {
        seed: saved.seed, recent, promoted, lastPlayed: saved.lastPlayed, nextSeed: null,
        batchOnline: saved.batchOnline,
        requestedSeed: null, buffer: null, pending: null, removedDuringRequest: new Set(), publish: shouldFetch,
        abort: new AbortController(),
      };
      this.phase = this.suggestions.length ? 'ready' : 'idle';
      if (shouldFetch) this.requestLocal(this.local, saved.seed);
    }
    this.revision++;
  }

  connect(): () => void {
    let online = connectivity.online;
    const unsubscribe = connectivity.subscribe(() => {
      if (online === connectivity.online) return;
      online = connectivity.online;
      if (this.mode === 'offline') this.updateLocalQuery();
      else if (online) this.retry();
    });
    const unsubscribePrefs = recommendationPreferences.connect((settings) => {
      this.configureOffline(settings.offlineEnabled, settings.arousalBelow, settings.arousalAbove, settings.minimumSimilarity);
    });
    void recommendationPreferences.load().catch(() => {});
    return () => {
      unsubscribe();
      unsubscribePrefs();
      this.reset(null);
    };
  }

  configureOffline(enabled: boolean, below: number, above: number, minimumSimilarity: number): void {
    const range = `${below}:${above}:${minimumSimilarity}`;
    const changed = this.range !== range;
    this.range = range;
    this.offlineEnabled = enabled;
    if (!enabled && this.mode === 'offline') this.setMode('radio');
    else if (changed && this.mode === 'offline') this.updateLocalQuery();
  }

  setMode(mode: 'offline' | 'radio', active?: Track | null): void {
    if (mode === this.mode || (mode === 'offline' && !this.offlineEnabled)) return;
    if (active !== undefined) this.lastActive = active?.youtubeId ?? null;
    const id = this.lastActive;
    this.mode = mode;
    this.session?.abort.abort();
    this.local?.abort.abort();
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

  async revalidateLocalSuggestions(): Promise<boolean> {
    const session = this.local;
    if (!session || !this.suggestions.length) return true;
    const suggestions = this.suggestions;
    const checked = new Set(suggestions.map((track) => track.youtubeId));
    const eligible = await eligibleLocalCandidateIds(suggestions);
    // A replacement batch can arrive while the catalogue read is in flight.
    if (session !== this.local || this.suggestions.some((track) => !checked.has(track.youtubeId)))
      return false;
    const remaining = this.suggestions.filter((track) => eligible.has(track.youtubeId!));
    if (remaining.length === this.suggestions.length) return true;
    this.suggestions = remaining;
    if (!remaining.length) {
      this.reason = 'noCandidates';
      this.phase = 'empty';
    }
    return true;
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
      remember(this.session.promoted, picked.youtubeId!, RADIO_PROMOTED_LIMIT);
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
      if (local?.promoted.has(this.lastActive)) {
        local.lastPlayed = this.lastActive;
        this.revision++;
      }
      return;
    }
    const session = this.session;
    if (!session?.promoted.delete(track.youtubeId!)) return;
    session.lastPlayed = track.youtubeId!;
    this.revision++;
    this.refill();
  }

  retry(): void {
    if (this.mode === 'offline') {
      const local = this.local;
      if (local && !local.pending && !this.suggestions.length) {
        local.publish = true;
        void this.requestLocal(local, local.lastPlayed ?? local.seed);
      }
      return;
    }
    if (this.session) this.session.failed = false;
    this.refill();
  }

  async waitForNext(): Promise<void> {
    const local = this.mode === 'offline' ? this.local : null;
    const pending = () => local ? local.pending : this.pending;
    const signal = (local ?? this.session)?.abort.signal;
    if (!signal || !pending() || this.suggestions.length) return;
    // Give an in-flight request a short head start at the end of a very short track.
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
        const request = pending();
        if (request && !this.suggestions.length) void request.then(check);
        else done();
      };
      const timer = setTimeout(done, END_WAIT_MS);
      signal.addEventListener('abort', done, { once: true });
      check();
    });
  }

  /** Release the next local batch after Playback exhausts the playable suggestions. */
  finishLocalBatch(track: Track): void {
    const local = this.local;
    if (this.mode !== 'offline' || !local) return;
    const batchHadTracks = this.suggestions.length > 0 || local.promoted.size > 0;
    if (this.suggestions.length) {
      this.suggestions = [];
      this.reason = connectivity.online ? 'noCandidates' : 'noOfflineAudio';
      this.phase = 'empty';
    }
    // A batch ranked online may have crowded cached tracks out of the results.
    // Try once with the offline availability filter if no suggestion became a seed.
    if (batchHadTracks && !local.lastPlayed && !local.pending &&
        !connectivity.online && local.batchOnline !== false) {
      local.publish = true;
      void this.requestLocal(local, local.seed);
      return;
    }
    this.prepareLocal(track, true);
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

  removeLocalCandidates(tracks: readonly Track[]): void {
    const local = this.local;
    if (this.mode !== 'offline' || !local) return;
    const removed = new Set(tracks.flatMap((track) =>
      track.inLibrary === false && track.youtubeId ? [track.youtubeId] : [],
    ));
    if (!removed.size) return;
    if (local.pending) for (const id of removed) local.removedDuringRequest.add(id);

    const keep = (track: Track) => !removed.has(track.youtubeId!);
    if (local.buffer) {
      local.buffer = local.nextSeed && removed.has(local.nextSeed)
        ? { ...local.buffer, tracks: [], reason: 'seedUnavailable' }
        : { ...local.buffer, tracks: local.buffer.tracks.filter(keep) };
    }
    const remaining = this.suggestions.filter(keep);
    if (remaining.length === this.suggestions.length) return;
    this.suggestions = remaining;
    if (remaining.length || local.pending) return;

    // Refill only when a removal used up the visible batch.
    const seed = local.lastPlayed ?? local.seed;
    if (removed.has(seed)) {
      this.phase = 'empty';
      this.reason = 'seedUnavailable';
      return;
    }
    local.publish = true;
    this.requestLocal(local, seed);
  }

  hideLocalSuggestion(id: string): void {
    const local = this.local;
    if (this.mode !== 'offline' || !local) return;
    if (local.pending) (local.excludedDuringRequest ??= new Set()).add(id);
    if (local.buffer) local.buffer = { ...local.buffer, tracks: local.buffer.tracks.filter((track) => track.youtubeId !== id) };
    const remaining = this.suggestions.filter((track) => track.youtubeId !== id);
    if (remaining.length !== this.suggestions.length) {
      this.suggestions = remaining;
      if (!remaining.length) {
        local.publish = true;
        if (!local.pending) void this.requestLocal(local, local.lastPlayed ?? local.seed);
      }
    }
  }

  private updateLocalQuery(): void {
    const local = this.local;
    // Updated filters apply to the next batch. Playback checks availability for published tracks.
    if (!local || local.pending || this.suggestions.length) return;
    if (local.buffer && local.nextSeed) {
      void this.requestLocal(local, local.nextSeed);
    } else if (this.phase === 'error' || (this.phase === 'empty' && this.reason !== 'seedUnavailable')) {
      this.retry();
    }
  }

  private startLocal(id: string | null): void {
    const previous = this.local;
    previous?.abort.abort();
    this.local = id ? {
      seed: id, recent: previous?.recent ?? new Set([id]), promoted: new Set(),
      lastPlayed: null, nextSeed: null, requestedSeed: null, buffer: null,
      pending: null, removedDuringRequest: new Set(), publish: true, abort: new AbortController(),
    } : null;
    this.suggestions = [];
    this.reason = null;
    this.phase = 'idle';
    if (this.local) this.requestLocal(this.local, id!);
  }

  private requestLocal(session: LocalSession, seed: string): Promise<void> {
    const online = connectivity.online;
    const range = this.range;
    const filtersChanged = () => online !== connectivity.online || range !== this.range;
    if (session.requestedSeed !== seed || !session.batchId) session.batchId = crypto.randomUUID();
    session.requestedSeed = seed;
    session.nextSeed = seed;
    session.buffer = null;
    this.phase = 'loading';
    const batchId = session.batchId;
    const fetch = async () => {
      // A native ranking call may outlive its renderer session. Skip superseded
      // sessions before dispatch and let the latest session use the next slot.
      if (this.localRequest) await this.localRequest;
      if (session.abort.signal.aborted || filtersChanged() || session.removedDuringRequest.has(seed) ||
          (session.lastPlayed && session.lastPlayed !== seed)) return null;
      const excluded = [...new Set([...this.queued, ...session.recent])];
      try {
        this.localRequest = this.fetchLocal(seed, excluded, online, batchId).catch(() => null);
        return await this.localRequest;
      } catch {
        return null;
      } finally {
        this.localRequest = null;
      }
    };
    session.pending = fetch().then((response) => {
      if (session !== this.local || this.mode !== 'offline') return;
      if (session.lastPlayed && session.lastPlayed !== seed) return;
      const removed = session.removedDuringRequest;
      const seedRemoved = removed.has(seed);
      if (!seedRemoved && filtersChanged()) return;
      const page = seedRemoved
        ? { tracks: [], reason: 'seedUnavailable', online }
        : response && {
            ...response, online, tracks: response.tracks.filter((track) =>
              !removed.has(track.youtubeId!) && !session.excludedDuringRequest?.has(track.youtubeId!)),
          };
      if (!page) {
        this.phase = 'error';
        return;
      }
      if (session.publish) this.applyLocal(session, page, seed);
      else session.buffer = page;
    }).finally(() => {
      const seedRemoved = session.removedDuringRequest.has(seed);
      session.removedDuringRequest.clear();
      session.excludedDuringRequest?.clear();
      session.pending = null;
      if (session !== this.local) return;
      if (session.lastPlayed && session.lastPlayed !== seed) {
        this.prepareLocal(null, session.publish);
      } else if (!seedRemoved && filtersChanged()) {
        return this.requestLocal(session, seed);
      }
    });
    return session.pending;
  }

  private applyLocal(session: LocalSession, response: LocalBatch, seed: string): void {
    const accepted: Track[] = [];
    for (const track of response.tracks) {
      if (!isPlayable(track) || this.queued.has(track.youtubeId!) || session.recent.has(track.youtubeId!)) continue;
      remember(session.recent, track.youtubeId!, RADIO_RECENT_LIMIT);
      accepted.push(track);
    }
    session.seed = seed;
    session.batchOnline = response.online;
    session.publish = false;
    session.buffer = null;
    session.batchId = undefined;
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
    if (this.backlog.length && this.suggestions.length < RADIO_VISIBLE_TRACKS) {
      this.suggestions = [
        ...this.suggestions,
        ...this.backlog.splice(0, RADIO_VISIBLE_TRACKS - this.suggestions.length),
      ];
    }
    if (session.exhausted && session.lastPlayed && session.lastPlayed !== session.youtubeId) {
      session.youtubeId = session.lastPlayed;
      session.continuation = null;
      session.cursors.clear();
      session.noProgress = 0;
      session.exhausted = false;
      this.revision++;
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
      const page = await connectivity.automatic(
        () => this.fetchPage(session.youtubeId, session.continuation),
        () => session === this.session,
        session.abort.signal,
      );
      if (session !== this.session) return;
      if (!Array.isArray(page?.tracks)) throw new Error('Invalid radio page');
      for (const track of page.tracks) {
        if (
          !isPlayable(track) ||
          this.queued.has(track.youtubeId!) ||
          session.recent.has(track.youtubeId!)
        )
          continue;
        remember(session.recent, track.youtubeId!, RADIO_RECENT_LIMIT);
        this.backlog.push(track);
      }
      session.noProgress = this.backlog.length ? 0 : session.noProgress + 1;
      const token = page.continuation;
      session.exhausted =
        !token || session.cursors.has(token) || session.noProgress >= RADIO_MAX_EMPTY_PAGES;
      session.continuation = token;
      if (token) remember(session.cursors, token, RADIO_CURSOR_LIMIT);
      this.revision++;
    } catch {
      if (session === this.session) session.failed = true;
    }
  }
}
