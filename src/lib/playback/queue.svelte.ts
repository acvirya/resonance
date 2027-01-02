import { player } from './player.svelte';
import type { Track } from '$lib/types/music';
import { library } from '$lib/stores/library.svelte';
import { isPlayable, trackIdentity } from '$lib/services/tracks';
import { lookupAvailableAudio } from '$lib/services/catalogue-query';
import { invoke } from '@tauri-apps/api/core';
import { online } from '$lib/stores/online.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
import type { PlaybackCheckpoint } from './playback-session';
import { sourceFailure } from '$lib/services/source-failure';
import { undo } from '$lib/stores/undo.svelte';
import { RadioQueue } from './radio-queue.svelte';
import { rememberAnalysisInteraction } from '$lib/recommendation/settings.svelte';
import { checkpointHistory, eventHistory, type Action } from '$lib/events/history';
import { milliseconds, PlaybackEvents, queueIds, type PlaybackTrigger, type QueueSource,
  type SkipReason } from './playback-events';

export type RepeatMode = 'off' | 'queue' | 'one';

type QueueReplacement = { commit: () => void; retry: () => Promise<boolean> };

const HISTORY_LIMIT = 100;
const MAX_AUTO_FAILURES = 25;

function sameTrack(a: Track | null | undefined, b: Track | null | undefined): boolean {
  return (
    !!a && !!b && a.id === b.id && a.source === b.source && trackIdentity(a) === trackIdentity(b)
  );
}

function sameEntry(a: Track | null | undefined, b: Track | null | undefined): boolean {
  return !!a && !!b && !!a.queueEntryId && a.queueEntryId === b.queueEntryId;
}

function entries(tracks: Track[]): Track[] {
  const used = new Set<string>();
  return tracks.map((track) => {
    const queueEntryId =
      track.queueEntryId && !used.has(track.queueEntryId)
        ? track.queueEntryId
        : crypto.randomUUID();
    used.add(queueEntryId);
    return track.queueEntryId === queueEntryId ? track : { ...track, queueEntryId };
  });
}

function newEntry(track: Track): Track {
  return { ...track, queueEntryId: crypto.randomUUID() };
}

async function readOfflineSources(ids: string[]): Promise<Set<string> | null> {
  try {
    return await lookupAvailableAudio(ids);
  } catch (error) {
    toasts.show(`Could not check offline audio: ${String(error)}`);
    return null;
  }
}

export class QueueStore {
  private current = $state.raw<Track | null>(null);
  private items = $state.raw<Track[]>([]);
  get queue(): Track[] {
    return this.items;
  }
  set queue(tracks: Track[]) {
    this.items = entries(tracks);
    this.radio.updateQueue(this.items);
  }
  get currentTrack(): Track | null {
    return this.current;
  }
  set currentTrack(track: Track | null) {
    this.current = !track
      ? null
      : (this.items.find((item) =>
          track.queueEntryId ? sameEntry(item, track) : item === track || sameTrack(item, track),
        ) ?? (track.queueEntryId ? track : newEntry(track)));
  }
  get loadingTrack(): Track | null {
    return this.loadingEntry;
  }
  /** Refresh the display metadata without replacing queue occurrence identities. */
  refreshTracks(project: (track: Track) => Track): void {
    const refresh = (track: Track): Track => {
      const updated = project(track);
      return updated === track ? track : { ...updated, queueEntryId: track.queueEntryId };
    };
    const refreshList = (tracks: Track[]): Track[] => {
      const next = tracks.map(refresh);
      return next.some((track, index) => track !== tracks[index]) ? next : tracks;
    };
    this.items = refreshList(this.items);
    this.history = refreshList(this.history);
    this.shufflePool = refreshList(this.shufflePool);
    if (this.current) {
      const updated = this.items.find((item) => sameEntry(item, this.current)) ?? refresh(this.current);
      if (updated !== this.current) this.current = updated;
    }
    this.radio.refreshTracks(project);
  }
  isShuffled = $state(false);
  repeatMode = $state<RepeatMode>('off');
  isDrawerOpen = $state(false);
  isNavigating = $state(false);

  private history = $state.raw<Track[]>([]);
  private shufflePool: Track[] = [];
  private shuffleCycleStarted = false;
  private navigationTail: Promise<void> = Promise.resolve();
  private pendingPlaylist?: symbol;
  private pendingActions = 0;
  private readonly undoScope = Symbol('queue');
  private generation = 0;
  private failureNotice?: { id: number; entryId?: string };
  private reportedFailure?: unknown;
  private replacingGeneration: number | null = null;
  private shuffleChanged = false;
  private repeatChanged = false;
  private loadingEntry = $state.raw<Track | null>(null);
  private offlineSources = new Set<string>();
  private autoAdvanceOnFailure = false;
  private failedEntries = new Set<string>();
  private consecutiveFailures = 0;
  private unavailableSources = new Set<string>();
  queueId = $state<string>(crypto.randomUUID());
  private restored = false;
  private pendingStart: { action: Action; trigger: PlaybackTrigger } | null = null;

  private recordAdded(action: Action, tracks: Track[], offset: number, source: QueueSource,
    suggestion?: 'autoplay' | 'suggestion') {
    const intent = suggestion ?? (tracks.length !== 1 || source === 'playlist' || source === 'undo' ? 'group' : 'single');
    tracks.forEach((track, index) => action.record('queue_add', {
      ...queueIds(this.queueId, track), index: offset + index, source, intent,
    }));
  }

  private resetIdentity(action: Action, reason: 'cleared' | 'replaced') {
    if (this.queue.length) action.record('queue_reset', { queueId: this.queueId, reason });
    this.queueId = crypto.randomUUID();
  }

  private sample() {
    return player.playbackSample();
  }

  private startPlayback(track: Track, action: Action, trigger: PlaybackTrigger): void {
    this.pendingStart = null;
    this.events.start(action, this.queueId, track, this.sample(), trigger);
    this.radio.recordPlayed(track);
    library.recordPlay(track);
  }

  setRecommendationMode(mode: 'offline' | 'radio'): void {
    this.radio.setMode(mode, mode === 'offline' && this.pendingStart ? null : this.currentTrack);
  }

  checkpointEvents(): void {
    const sessionId = this.events.sessionId;
    if (!sessionId) return;
    const sample = this.sample();
    void checkpointHistory(sessionId, milliseconds(sample.position), sample.playedMs);
  }

  private stopSession(action: Action, skipReason?: SkipReason): Promise<void> {
    this.pendingStart = null;
    const sample = this.sample();
    const completed = player.isFinished && !player.error;
    if (!completed && skipReason && this.currentTrack && this.events.sessionId)
      this.events.skip(action, this.queueId, this.currentTrack, skipReason, sample.position);
    this.events.end(action, sample, completed ? 'completed' : skipReason ? 'skipped' : 'stopped');
    return player.stop();
  }

  stop(): Promise<void> {
    this.invalidateNavigation();
    return this.stopSession(this.events.history.action('Stop playback'));
  }

  private rememberChange(
    label: string,
    { movedFrom, clearsQueue }: { movedFrom?: number; clearsQueue?: boolean } = {},
  ): void {
    const items = this.queue,
      current = this.currentTrack,
      history = this.history,
      radioSeed = this.radio.seedId;
    const radio = clearsQueue ? this.radio.snapshot() : undefined;
    const position = player.currentTime;
    undo.record(label, async () => {
      const action = this.events.history.action(`Undo ${label.toLowerCase()}`, 'undo');
      this.invalidateNavigation();
      const generation = this.generation;
      const interrupted = this.loadingEntry !== null;
      const activePosition = player.currentTime;
      // Cancel a resolving source before restoring the snapshot. It must not start
      // later and replace the audio while the queue still points to another entry.
      const stopped = interrupted ? this.stopSession(action) : undefined;
      const refresh = (track: Track): Track => ({
        ...library.snapshot(track),
        queueEntryId: track.queueEntryId,
      });
      const previous = this.queue;
      if (label === 'Clear queue') {
        this.resetIdentity(action, 'replaced');
        this.queue = items.map(refresh);
        this.recordAdded(action, this.queue, 0, 'undo');
      } else {
        const before = new Set(previous.map((track) => track.queueEntryId));
        const restored = new Set(items.map((track) => track.queueEntryId));
        previous.forEach((track, previousIndex) => {
          if (!restored.has(track.queueEntryId))
            action.record('queue_remove', { ...queueIds(this.queueId, track), previousIndex });
        });
        this.queue = items.map(refresh);
        this.queue.forEach((track, index) => {
          if (!before.has(track.queueEntryId)) this.recordAdded(action, [track], index, 'undo');
        });
        if (movedFrom !== undefined && items[movedFrom]) {
          const fromIndex = previous.findIndex((track) => sameEntry(track, items[movedFrom]));
          if (fromIndex >= 0 && fromIndex !== movedFrom) action.record('queue_reorder', {
            ...queueIds(this.queueId, items[movedFrom]), fromIndex, toIndex: movedFrom,
          });
        }
      }
      if (radio && radio.mode === this.radio.mode) {
        this.radio.restore(radio, current);
        this.radio.refreshTracks((track) => library.snapshot(track));
        if (radio.mode === 'offline') void this.revalidateSuggestions();
      } else if (this.radio.seedId !== radioSeed) {
        this.radio.reset(radioSeed);
      }
      this.history = history.map(refresh);
      this.shufflePool = [];
      this.shuffleCycleStarted = false;
      this.failedEntries.clear();
      this.consecutiveFailures = 0;
      this.unavailableSources.clear();
      if (!this.currentTrack || !this.queue.some((track) => sameEntry(track, this.currentTrack))) {
        await (stopped ?? this.stopSession(action));
        if (generation !== this.generation) return;
        this.currentTrack = current ? refresh(current) : null;
        player.restorePosition(position);
      } else if (interrupted) {
        await stopped;
        if (generation === this.generation) player.restorePosition(activePosition);
      }
    }, this.undoScope);
  }
  private allowed(track: Track): boolean {
    return (
      this.available(track) &&
      !this.failedEntries.has(track.queueEntryId ?? '') &&
      !this.unavailableSources.has(trackIdentity(track))
    );
  }
  private dismissFailure(): void {
    if (!this.failureNotice) return;
    toasts.dismiss(this.failureNotice.id);
    this.failureNotice = undefined;
  }
  private cancelPendingPlayback(): boolean {
    this.pendingPlaylist = undefined;
    return player.cancelPendingResume();
  }
  private invalidateNavigation(): void {
    this.pendingPlaylist = undefined;
    this.generation++;
    this.dismissFailure();
  }
  reportFailure(track: Track, error: unknown, retryReplacement?: () => Promise<boolean>, advance = false): void {
    if (error && typeof error === 'object' && this.reportedFailure === error) return;
    this.reportedFailure = error;
    this.dismissFailure();
    const failure = sourceFailure(error);
    if (!retryReplacement) {
      this.failedEntries.add(track.queueEntryId!);
      if (advance) this.consecutiveFailures++;
      if (['private', 'deleted', 'restricted'].includes(failure.code))
        this.unavailableSources.add(trackIdentity(track));
    }
    if (advance) {
      toasts.show(`Skipped ${track.title}: ${failure.message}`, 'error');
      return;
    }
    const message = `${track.title}: ${failure.message}`;
    const retry = retryReplacement ??
      (() => this.playTrack(track, this.events.history.action('Retry playback'), 'retry'));
    const skip = () => this.serialize(async () => {
      const action = this.events.history.action('Skip unavailable track');
      this.events.skip(action, this.queueId, track, 'source_unavailable');
      if (!(await this.refreshOffline([track, ...this.radio.suggestions]))) return false;
      return this.advance(track, true, action);
    });
    // A click may already be queued when the notification is dismissed.
    const guard = (run: () => Promise<boolean>) => () => {
      if (id === undefined || this.failureNotice?.id !== id) return;
      this.dismissFailure();
      return run();
    };
    const actions = [{ label: 'Retry', run: guard(retry) }];
    if (!retryReplacement) actions.push({ label: 'Skip', run: guard(skip) });
    const id = toasts.show(message, 'error', actions, false);
    if (id !== undefined) this.failureNotice = { id, entryId: track.queueEntryId };
  }
  private async refreshOffline(extra: (Track | null)[] = [], tracks = this.queue): Promise<boolean> {
    if (connectivity.online) return true;
    const generation = this.generation;
    const candidates = [...tracks, ...extra].filter(isPlayable);
    const available = await readOfflineSources(candidates.map((track) => track.youtubeId!));
    if (generation !== this.generation) return false;
    // The player will still verify the file when resolving the selected source.
    this.offlineSources = available ?? new Set(candidates
      .filter((track) => library.snapshot(track).downloaded)
      .map((track) => track.youtubeId!));
    return available !== null || this.offlineSources.size > 0;
  }

  private async revalidateSuggestions(): Promise<boolean> {
    try {
      const generation = this.generation;
      return await this.radio.revalidateLocalSuggestions() && generation === this.generation;
    } catch (error) {
      toasts.show(`Could not check offline recommendations: ${String(error)}`);
      return false;
    }
  }

  private available(track: Track): boolean {
    return connectivity.online || this.offlineSources.has(track.youtubeId ?? '');
  }

  constructor(readonly radio = new RadioQueue(), private readonly events = new PlaybackEvents(eventHistory)) {
    player.setOnTrackEnd((filePath) => {
      void this.playNext(true, filePath);
    });
    player.setOnTrackFailure((filePath) => {
      const track = this.currentTrack;
      if (!track || trackIdentity(track) !== filePath) return;
      const action = this.events.history.action('Playback failed', 'automatic');
      this.events.end(action, this.sample(), 'error');
      const advance = this.autoAdvanceOnFailure;
      this.reportFailure(track, player.failure ?? player.error, undefined, advance);
      if (advance) void this.serialize(async () => {
        if (!sameEntry(this.currentTrack, track) || this.pendingActions > 1) return false;
        this.events.skip(action, this.queueId, track, 'playback_error');
        if (!(await this.refreshOffline([track, ...this.radio.suggestions]))) return false;
        return this.advance(track, true, action);
      });
    });
  }

  get sessionHistory(): Track[] {
    return this.history;
  }

  /** A late startup read must never replace an action already taken by the user. */
  restoreSession(tracks: Track[], saved: PlaybackCheckpoint): boolean {
    if (this.generation !== 0 || this.currentTrack || this.queue.length) return false;
    this.generation++;
    this.queueId = saved.queueId ?? this.queueId;
    this.restored = true;
    const current = saved.currentTrack;
    const restored = saved.queueEmpty ? [] : tracks;
    // The active checkpoint may already contain newer native metadata than the queue chunks.
    this.queue = current
      ? restored.map((item) =>
          sameTrack(item, current) ? { ...item, ...current, queueEntryId: item.queueEntryId } : item,
        )
      : restored;
    if (current) {
      const occurrence = this.queue.find((track) => sameEntry(track, current));
      // An ID reused by a different source must not redirect playback to it.
      const conflict = occurrence && !sameTrack(occurrence, current);
      const active = conflict || !current.queueEntryId
        ? this.queue.find((track) => sameTrack(track, current))
        : occurrence;
      if (active) {
        this.currentTrack = active;
      } else {
        const entry = conflict ? newEntry(current) : current;
        this.queue = [...this.queue, entry];
        this.currentTrack = entry;
      }
    }
    // Visits can repeat the same occurrence. Only the queue needs unique IDs.
    this.history = saved.history.slice(-HISTORY_LIMIT);
    if (!this.shuffleChanged) this.isShuffled = saved.isShuffled;
    if (!this.repeatChanged) this.repeatMode = saved.repeatMode;
    if (this.queue.length && saved.radio) this.radio.restore(saved.radio, this.currentTrack);
    player.restoreVolume(saved.volume);
    const duration = saved.currentTrack?.duration ?? 0;
    player.restorePosition(
      duration > 0 ? Math.min(saved.currentTime, duration) : saved.currentTime,
    );
    return true;
  }

  toggleDrawer(): void {
    this.isDrawerOpen = !this.isDrawerOpen;
  }

  private serialize(action: () => Promise<boolean>, replacesQueue = false): Promise<boolean> {
    const generation = this.generation;
    if (replacesQueue) this.replacingGeneration = generation;
    this.pendingActions += 1;
    this.isNavigating = true;
    const result = this.navigationTail.then(() =>
      generation === this.generation ? action() : false,
    );
    const done = () => {
      if (replacesQueue && this.replacingGeneration === generation) this.replacingGeneration = null;
      this.pendingActions -= 1;
      this.isNavigating = this.pendingActions > 0;
    };
    this.navigationTail = result.then(done, done);
    return result;
  }

  private playableQueue(): Track[] {
    return this.queue.filter((track) => isPlayable(track) && this.allowed(track));
  }

  /** Memulai lagu dari Collections: bersihkan antrean lama dan set daftar baru */
  setQueue(tracks: Track[], startTrack?: Track): void {
    player.cancelPendingResume();
    const seed = isPlayable(startTrack) ? startTrack : tracks.find(isPlayable);
    const action = this.events.history.action('Replace queue');
    this.invalidateNavigation();
    if (this.loadingEntry) void this.stopSession(action, 'direct_play');
    this.replaceQueue(tracks.map(newEntry), action, 'direct_play', seed?.youtubeId ?? null);
    if (startTrack) {
      const index = tracks.indexOf(startTrack);
      const start = this.queue[index] ?? this.queue.find((item) => sameTrack(item, startTrack));
      if (start) void this.playTrack(start, action);
    }
  }

  private replaceQueue(tracks: Track[], action: Action, source: QueueSource, seed: string | null = null): void {
    // Queue next/last can initialize an empty queue and must remain undoable.
    if (source === 'direct_play' || source === 'playlist') undo.discard(this.undoScope);
    this.resetIdentity(action, 'replaced');
    this.radio.reset(null);
    this.queue = tracks;
    this.recordAdded(action, this.queue, 0, source);
    this.failedEntries.clear();
    this.consecutiveFailures = 0;
    this.unavailableSources.clear();
    this.history = [];
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
    if (seed) this.radio.reset(seed);
  }

  private prepareReplacement(tracks: Track[], action: Action, source: QueueSource, seed?: string | null) {
    player.cancelPendingResume();
    this.invalidateNavigation();
    if (this.loadingEntry) player.cancelPendingLoad();
    if (this.currentTrack) return (first: Track) =>
      this.replaceQueue(tracks, action, source, first.youtubeId);
    this.replaceQueue(tracks, action, source, seed);
    return undefined;
  }

  async playPlaylist(id: string, where?: 'next' | 'last'): Promise<void> {
    // Only Play all replaces the queue. Keep explicit Next and Last additions independent.
    const request = Symbol();
    if (!where) this.pendingPlaylist = request;
    let tracks: Track[];
    try {
      tracks = await playlists.allTracks(id);
    } catch (error) {
      if (where || this.pendingPlaylist === request) toasts.show(error);
      if (this.pendingPlaylist === request) this.pendingPlaylist = undefined;
      return;
    }
    if (where) {
      this.queueMany(tracks, where);
    } else if (this.pendingPlaylist === request) {
      this.pendingPlaylist = undefined;
      await this.playAll(tracks);
    }
  }

  playAll(tracks: Track[], action = this.events.history.action('Play playlist'), source: QueueSource = 'playlist'): Promise<boolean> {
    const playable = tracks.filter(isPlayable).map(newEntry);
    if (!playable.length) return Promise.resolve(false);
    const commitQueue = this.prepareReplacement(playable, action, source);
    const generation = this.generation;
    return this.serialize(async () => {
      if (!(await this.refreshOffline([], commitQueue ? playable : this.queue)) ||
          generation !== this.generation) return false;
      const candidates = commitQueue ? playable : this.queue;
      const available = candidates.filter((track) => this.available(track));
      if (!connectivity.online && this.isShuffled) {
        for (const track of playable) {
          if (!this.available(track)) this.events.skip(action, this.queueId, track, 'offline_unavailable');
        }
      } else {
        this.firstAllowed(candidates, action);
      }
      if (available.length < playable.length)
        toasts.show('Offline mode skipped tracks without saved audio.', 'info');
      if (!available.length) {
        if (!commitQueue) await player.pause();
        return false;
      }
      const first = available[this.isShuffled ? Math.floor(Math.random() * available.length) : 0];
      if (!commitQueue) this.radio.reset(first.youtubeId!);
      return this.loadAndCommit(first, action, source === 'playlist' ? 'playlist' : 'queue', true, 0, 'direct_play',
        commitQueue && {
          commit: () => commitQueue(first),
          retry: () => this.playAll(tracks, this.events.history.action('Retry playlist'), source),
        });
    }, !!commitQueue);
  }

  private deferQueueInsertion(insert: () => void): boolean {
    if (this.replacingGeneration !== this.generation) return false;
    // Apply the requested insertion to the queue that survives the switch.
    void this.serialize(async () => {
      insert();
      return true;
    });
    return true;
  }

  private nextInsertionIndex(): number {
    // A pending first play is an anchor. An idle queue still has upcoming tracks.
    const anchor = this.loadingEntry ?? this.currentTrack ?? (this.isNavigating ? this.queue[0] : null);
    if (!anchor) return 0;
    const index = this.queue.findIndex((track) => sameEntry(track, anchor));
    return index < 0 ? this.queue.length : index + 1;
  }

  queueMany(tracks: Track[], position: 'next' | 'last', kind: 'playlist' | 'mix' = 'playlist'): void {
    if (this.deferQueueInsertion(() => this.queueMany(tracks, position, kind))) return;
    const playable = tracks.filter(isPlayable).map(newEntry);
    if (!playable.length) return;
    rememberAnalysisInteraction(playable.map((track) => track.youtubeId));
    this.rememberChange(`Add ${kind} to queue`);
    const action = this.events.history.action(`Queue ${kind} ${position}`);
    const source = position === 'next' ? 'queue_next' : 'queue_last';
    if (!this.queue.length) {
      this.playAll(playable, action, source);
      return;
    }
    const insertAt = position === 'next' ? this.nextInsertionIndex() : this.queue.length;
    this.queue = [...this.queue.slice(0, insertAt), ...playable, ...this.queue.slice(insertAt)];
    this.recordAdded(action, playable, insertAt, source);
    // Rebuild the remaining shuffle cycle to include newly queued tracks.
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
  }

  /** Dipanggil saat user mengklik lagu di Collections: buat antrean baru dengan lagu ini */
  playTrackSolo(track: Track, action = this.events.history.action('Play track'), source: QueueSource = 'direct_play'): Promise<boolean> {
    if (!isPlayable(track)) return Promise.resolve(false);
    const entry = newEntry(track);
    const commitQueue = this.prepareReplacement([entry], action, source, track.youtubeId);
    if (!commitQueue) return this.playTrack(entry, action);
    return this.serialize(() => this.loadAndCommit(entry, action, 'direct_play', true, 0, 'direct_play', {
      commit: () => commitQueue(entry),
      retry: () => this.playTrackSolo(track, this.events.history.action('Retry playback'), source),
    }), true);
  }

  /** Menyisipkan lagu tepat setelah lagu yang sedang aktif diputar */
  queueNext(track: Track): void {
    if (!isPlayable(track)) return;
    if (this.deferQueueInsertion(() => this.queueNext(track))) return;
    rememberAnalysisInteraction([track.youtubeId]);
    this.rememberChange('Queue next');
    const action = this.events.history.action('Queue next');
    track = newEntry(track);

    if (!this.queue.length) {
      void this.playTrackSolo(track, action, 'queue_next');
      return;
    }

    const insertAt = this.nextInsertionIndex();

    const updated = [...this.queue];
    updated.splice(insertAt, 0, track);
    this.queue = updated;
    this.recordAdded(action, [track], insertAt, 'queue_next');
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
  }

  /** Menambahkan lagu ke paling belakang antrean */
  queueLast(track: Track): void {
    if (!isPlayable(track)) return;
    if (this.deferQueueInsertion(() => this.queueLast(track))) return;
    rememberAnalysisInteraction([track.youtubeId]);
    this.rememberChange('Queue last');
    const action = this.events.history.action('Queue last');
    track = newEntry(track);

    if (!this.queue.length) {
      void this.playTrackSolo(track, action, 'queue_last');
      return;
    }

    this.queue = [...this.queue, track];
    this.recordAdded(action, [track], this.queue.length - 1, 'queue_last');
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
  }

  /** Hapus lagu tertentu dari antrean Playing Tracks */
  removeFromQueue(entry: number | string): void {
    const id = typeof entry === 'number' ? this.queue[entry]?.queueEntryId : entry;
    if (id) this.removeQueueEntries([id]);
  }

  removeQueueEntries(ids: string[]): void {
    const selected = new Set(ids);
    const removed = (track: Track) => selected.has(track.queueEntryId!);
    const items = this.queue;
    if (!items.some(removed)) return;
    this.rememberChange('Remove from queue', { clearsQueue: items.every(removed) });
    const action = this.events.history.action('Remove from queue');
    const current = this.currentTrack;
    const loading = this.loadingEntry;
    const isCurrent = current && removed(current);
    const isLoading = loading && removed(loading);
    if (this.failureNotice?.entryId && selected.has(this.failureNotice.entryId)) this.dismissFailure();
    // Removing an unrelated occurrence must not invalidate an in-flight Next.
    if (isCurrent || isLoading) {
      this.invalidateNavigation();
      if (!isCurrent) player.cancelPendingLoad();
    }

    this.queue = items.filter((track) => !removed(track));
    items.forEach((track, previousIndex) => {
      if (removed(track)) action.record('queue_remove', { ...queueIds(this.queueId, track), previousIndex });
    });
    if (isCurrent) {
      void this.stopSession(action, 'queue_removed');
      this.currentTrack = null;
    }
    if (this.queue.length === 0) this.radio.reset(null);
    this.shufflePool = this.shufflePool.filter((track) => !removed(track));

    if (isCurrent || isLoading) {
      const index = items.findIndex((track) => sameEntry(track, isLoading ? loading : current));
      const successor = items.slice(index + 1).find((track) => !removed(track)) ??
        (isCurrent ? this.queue.at(-1) : undefined);
      if (successor) void this.playTrack(successor, action, 'queue', 'queue_removed');
    }
  }

  clearQueue(): void {
    const action = this.events.history.action('Clear queue');
    if (this.queue.length) this.rememberChange('Clear queue', { clearsQueue: true });
    this.resetIdentity(action, 'cleared');
    this.invalidateNavigation();
    this.radio.reset(null);
    this.queue = [];
    this.currentTrack = null;
    this.history = [];
    this.shufflePool = [];
    void this.stopSession(action);
  }

  moveTrack(fromIndex: number, toIndex: number): void {
    if (
      !Number.isInteger(fromIndex) ||
      !Number.isInteger(toIndex) ||
      fromIndex < 0 ||
      fromIndex >= this.queue.length ||
      toIndex < 0 ||
      toIndex > this.queue.length
    )
      return;
    // Jika digeser ke posisi yang sama, abaikan
    if (fromIndex === toIndex || fromIndex + 1 === toIndex) return;
    const action = this.events.history.action('Reorder queue');
    const insertAt = toIndex > fromIndex ? toIndex - 1 : toIndex;
    this.rememberChange('Reorder queue', { movedFrom: fromIndex });
    const list = [...this.queue];
    const [moved] = list.splice(fromIndex, 1);
    if (!moved) return;
    list.splice(insertAt, 0, moved);
    this.queue = list;
    action.record('queue_reorder', { ...queueIds(this.queueId, moved), fromIndex, toIndex: insertAt });
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
  }

  toggleShuffle(): void {
    const fromEnabled = this.isShuffled;
    this.shuffleChanged = true;
    this.isShuffled = !this.isShuffled;
    this.events.history.action('Change shuffle').record('queue_shuffle_toggle',
      { queueId: this.queueId, fromEnabled, toEnabled: this.isShuffled });
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
  }

  cycleRepeat(): void {
    const mode = (value: RepeatMode) => value === 'queue' ? 'all' : value;
    const fromMode = mode(this.repeatMode);
    this.repeatChanged = true;
    this.repeatMode =
      this.repeatMode === 'off' ? 'queue' : this.repeatMode === 'queue' ? 'one' : 'off';
    this.events.history.action('Change repeat').record('queue_repeat_toggle',
      { queueId: this.queueId, fromMode, toMode: mode(this.repeatMode) });
  }

  private shuffledTracks(exclude: Track): Track[] {
    const tracks = this.playableQueue().filter((track) => !sameEntry(track, exclude));
    for (let i = tracks.length - 1; i > 0; i -= 1) {
      const j = Math.floor(Math.random() * (i + 1));
      [tracks[i], tracks[j]] = [tracks[j], tracks[i]];
    }
    return tracks;
  }

  peekNext(): Track | null {
    return (
      this.repeatTarget(this.currentTrack) ??
      this.chooseNext(this.currentTrack, false) ??
      this.nextRadioTrack() ??
      null
    );
  }

  private repeatTarget(track: Track | null): Track | null {
    return this.repeatMode === 'one' && track && this.allowed(track) ? track : null;
  }

  private firstAllowed(tracks: Track[], action?: Action): Track | undefined {
    return tracks.find((track) => {
      if (this.allowed(track)) return true;
      if (action) this.events.skip(action, this.queueId, track,
        this.available(track) ? 'source_unavailable' : 'offline_unavailable');
      return false;
    });
  }

  private nextRadioTrack(action?: Action): Track | undefined {
    if (this.repeatMode === 'off')
      return this.firstAllowed(this.radio.suggestions, action);
  }
  private chooseNext(current: Track | null, consume = true, action?: Action): Track | null {
    const ordered = this.queue.filter(isPlayable);
    if (!current) return this.firstAllowed(ordered, action) ?? null;

    // Mode Shuffle
    if (this.isShuffled) {
      const playable = this.playableQueue();
      if (!playable.length) {
        this.firstAllowed(ordered.filter((track) => !sameEntry(track, current)), action);
        return null;
      }
      this.shufflePool = this.shufflePool.filter((track) => this.allowed(track));
      if (this.shufflePool.length === 0) {
        if (this.repeatMode === 'off' && this.shuffleCycleStarted) return null;
        if (action) for (const track of ordered) {
          if (!sameEntry(current, track) && !this.allowed(track)) this.events.skip(action, this.queueId, track,
            this.available(track) ? 'source_unavailable' : 'offline_unavailable');
        }
        this.shufflePool = this.shuffledTracks(current);
        this.shuffleCycleStarted = true;
      }
      if (this.shufflePool.length === 0) {
        return this.repeatMode === 'off'
          ? null
          : this.allowed(current)
            ? current
            : playable[0];
      }
      return (consume ? this.shufflePool.shift() : this.shufflePool[0]) ?? null;
    }

    // Urutan Sekuensial Normal
    const index = ordered.findIndex((track) => sameEntry(track, current));
    if (index < 0) return this.firstAllowed(ordered, action) ?? null;
    const next = this.firstAllowed(ordered.slice(index + 1), action);
    if (next) return next;

    return this.repeatMode !== 'off'
      ? this.firstAllowed(ordered.slice(0, index + 1), action) ?? null
      : null;
  }

  private async loadAndCommit(
    track: Track, action: Action, trigger: PlaybackTrigger, recordHistory = true, startAt = 0,
    skipReason?: SkipReason, replacement?: QueueReplacement,
  ): Promise<boolean> {
    if (!isPlayable(track)) return false;
    this.dismissFailure();
    const generation = this.generation;
    const downloaded = library.snapshot(track).downloaded;
    if (!connectivity.online && !downloaded) {
      const snapshot = this.queue;
      const available = await readOfflineSources([track.youtubeId!]);
      if (
        !available ||
        generation !== this.generation ||
        (snapshot !== this.queue &&
          snapshot.some((item) => sameEntry(item, track)) &&
          !this.queue.some((item) => sameEntry(item, track)))
      )
        return false;
      if (!connectivity.online && !available.has(track.youtubeId!)) {
        this.events.skip(action, this.queueId, track, 'offline_unavailable');
        toasts.show('Offline mode skipped tracks without saved audio.', 'info');
        return false;
      }
    }
    if (!replacement && this.radio.mode === 'radio' && !this.radio.seedId && this.queue.length)
      this.radio.reset((this.queue.find(isPlayable) ?? track).youtubeId!);
    const previous = this.currentTrack;
    const previousQueueId = this.queueId;
    const requestedEntry = this.items.find((item) => sameEntry(item, track)) ?? track;
    const source = downloaded === track.downloaded ? track : { ...track, downloaded };
    // A catalogue edit replaces the entry object even when the occurrence ID stays the same.

    this.loadingEntry = track;
    const automatic = !replacement && skipReason !== 'direct_play' &&
      ['next', 'repeat', 'up_next', 'queue', 'session_restore'].includes(trigger);
    const previousSample = this.sample();
    let switched = false;
    const commit = (sample: ReturnType<QueueStore['sample']>) => {
      switched = true;
      replacement?.commit();
      if (this.events.sessionId) {
        if (player.isFinished) {
          this.events.end(action, sample, 'completed');
        } else {
          if (previous && skipReason) this.events.skip(action, previousQueueId, previous, skipReason, sample.position);
          this.events.end(action, sample, skipReason ? 'skipped' : 'stopped');
        }
      }
      // A decoder can start successfully and fail a few seconds later. Keep the
      // failed entries across automatic handoffs until a track actually finishes.
      if (!automatic) {
        this.failedEntries.clear();
        this.consecutiveFailures = 0;
      }
      if (!replacement && recordHistory && previous && !sameEntry(previous, track)) {
        this.history = [...this.history, previous].slice(-HISTORY_LIMIT);
      }
      // Publish the occurrence in the same turn as the audio clock and duration change.
      this.currentTrack = track;
      this.autoAdvanceOnFailure = automatic;
      this.restored = false;
    };
    let loaded: boolean;
    try {
      loaded = await player.loadTrack(source, startAt, commit, automatic && !skipReason);
    } finally {
      this.loadingEntry = null;
    }
    if (!loaded && generation === this.generation && player.error && this.pendingActions <= 1) {
      this.reportFailure(track, player.failure ?? player.error, replacement?.retry, automatic);
      if (!replacement && !automatic && player.isPlaying) await player.pause();
    }
    if (!loaded || generation !== this.generation) return false;
    if (!switched) commit(previousSample);
    if (!player.isPlaying) {
      this.pendingStart = { action, trigger };
    } else {
      this.startPlayback(track, action, trigger);
    }
    if (track.source !== 'youtube') return true;
    void connectivity.automatic(
      () => invoke<Track>('online_metadata', { youtubeId: track.youtubeId }),
      () => generation === this.generation && this.currentTrack === requestedEntry,
    ).catch(() => null).then((updated) => {
      if (
        !updated ||
        generation !== this.generation ||
        !sameTrack(updated, track) ||
        this.currentTrack !== requestedEntry
      )
        return;
      const merged = library.replaceTrack(updated);
      this.refreshTracks((item) => (sameTrack(item, merged) ? merged : item));
      online.replaceTrack(merged);
      playlists.replaceTrack(merged);
    });
    return true;
  }

  playTrack(
    selected: Track,
    action = this.events.history.action('Play track'),
    trigger: PlaybackTrigger = 'direct_play',
    skipReason: SkipReason = 'direct_play',
  ): Promise<boolean> {
    const entryId =
      selected.queueEntryId ?? this.queue.find((item) => sameTrack(item, selected))?.queueEntryId;
    if (!entryId) return Promise.resolve(false);
    this.cancelPendingPlayback();
    return this.serialize(async () => {
      // A previous navigation or an edit may have replaced this occurrence.
      const offlineRemoval = skipReason === 'queue_removed' && !connectivity.online;
      if (offlineRemoval && !(await this.refreshOffline())) return false;
      const index = this.queue.findIndex((item) => item.queueEntryId === entryId);
      if (index < 0) return false;
      const track = offlineRemoval
        ? this.firstAllowed(this.queue.slice(index).filter(isPlayable), action)
        : this.queue[index];
      if (!track) return false;
      this.failedEntries.delete(track.queueEntryId!);
      this.unavailableSources.delete(trackIdentity(track));
      const loaded = await this.loadAndCommit(track, action, trigger, true, 0, skipReason);
      if (!loaded && skipReason === 'queue_removed' && player.error && this.pendingActions <= 1) {
        this.events.skip(action, this.queueId, track, 'playback_error');
        return this.advance(track, true, action);
      }
      if (loaded) {
        this.shufflePool = [];
        this.shuffleCycleStarted = false;
      }
      return loaded;
    });
  }

  playNext(automatic = false, expectedFilePath?: string): Promise<boolean> {
    if (!automatic) this.cancelPendingPlayback();
    const expectedEntryId = this.currentTrack?.queueEntryId;
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (
        automatic &&
        (!current ||
          current.queueEntryId !== expectedEntryId ||
          trackIdentity(current) !== expectedFilePath ||
          !player.isFinished)
      ) {
        return false;
      }
      const action = this.events.history.action(automatic ? 'Track completed' : 'Next track',
        automatic ? 'automatic' : 'user');
      if (automatic) {
        this.events.end(action, this.sample(), 'completed');
        this.failedEntries.clear();
        this.consecutiveFailures = 0;
      }

      const radioTracks = this.repeatMode === 'off' ? this.radio.suggestions : [];
      if (!(await this.refreshOffline([current, ...radioTracks]))) return false;
      if (
        !connectivity.online &&
        this.queue.some((track) => isPlayable(track) && !this.available(track))
      )
        toasts.show('Offline mode skipped tracks without saved audio.', 'info');
      return this.advance(current, automatic, action);
    });
  }

  private async advance(current: Track | null, automatic: boolean, action: Action, retries = MAX_AUTO_FAILURES): Promise<boolean> {
    if (automatic && this.consecutiveFailures >= MAX_AUTO_FAILURES) {
      await player.pause();
      return false;
    }
    const initialGeneration = this.generation;
    const repeated = automatic ? this.repeatTarget(current) : null;
    const next = repeated ?? this.chooseNext(current, true, action);
    const skipReason = automatic ? undefined : 'manual_next';
    if (next) {
      const loaded = await this.loadAndCommit(next, action, repeated ? 'repeat' : 'next', !repeated, 0, skipReason);
      if (loaded || initialGeneration !== this.generation || this.pendingActions > 1 || (!automatic && !player.error)) return loaded;
      if (!(await this.refreshOffline([next, ...this.radio.suggestions]))) return false;
      this.events.skip(action, this.queueId, next, this.available(next) ? 'playback_error' : 'offline_unavailable');
      this.failedEntries.add(next.queueEntryId!);
      if (retries > 0) return this.advance(next, automatic, action, retries - 1);
      await player.pause();
      return false;
    }
    if (current && this.repeatMode === 'off') return this.advanceRadio(current, automatic, action, retries);
    await player.pause();
    return false;
  }

  private async advanceRadio(current: Track, automatic: boolean, action: Action, retries: number): Promise<boolean> {
    if (automatic && this.consecutiveFailures >= MAX_AUTO_FAILURES) {
      await player.pause();
      return false;
    }
    const generation = this.generation;
    if (!(await this.revalidateSuggestions())) return false;
    if (this.radio.suggestions.length && !(await this.refreshOffline(this.radio.suggestions))) return false;
    // Queue next and repeat changes take priority over a pending radio lookup.
    if ((automatic && this.repeatTarget(current)) || this.chooseNext(current, false))
      return this.advance(current, automatic, action, retries);
    const recommendation = this.nextRadioTrack(action);
    if (recommendation) return this.tryRecommendation(recommendation, generation, automatic, action, retries);

    if (this.repeatMode === 'off') this.radio.finishLocalBatch(current);
    if (connectivity.online || this.radio.mode === 'offline') {
      const wasFinished = player.isFinished;
      await this.radio.waitForNext();
      if (generation !== this.generation || this.pendingActions > 1 || (wasFinished && !player.isFinished))
        return false;
      if (!(await this.revalidateSuggestions())) return false;
      if (!(await this.refreshOffline(this.radio.suggestions))) return false;
      if ((automatic && this.repeatTarget(current)) || this.chooseNext(current, false))
        return this.advance(current, automatic, action, retries);
      const refreshed = this.nextRadioTrack(action);
      if (refreshed) return this.tryRecommendation(refreshed, generation, automatic, action, retries);
    }
    await player.pause();
    return false;
  }

  private async tryRecommendation(track: Track, generation: number, automatic: boolean, action: Action, retries: number): Promise<boolean> {
    const skipReason = automatic ? undefined : 'manual_next';
    const loaded = await this.promoteRadioTrack(track, action, 'autoplay', skipReason);
    if (loaded || this.generation !== generation) return loaded;
    this.unavailableSources.add(trackIdentity(track));
    this.events.skip(action, this.queueId, track, this.available(track) ? 'playback_error' : 'offline_unavailable');
    if (this.pendingActions > 1) return false;
    if (retries > 0) return this.advanceRadio(this.currentTrack ?? track, automatic, action, retries - 1);
    await player.pause();
    return false;
  }

  playRadioTrack(track: Track): Promise<boolean> {
    this.cancelPendingPlayback();
    const action = this.events.history.action('Play from Up Next');
    return this.serialize(async () => {
      if (!(await this.revalidateSuggestions())) return false;
      if (!(await this.refreshOffline([track]))) return false;
      if (!this.available(track)) {
        toasts.show('This recommendation is unavailable offline.', 'info');
        return false;
      }
      if (this.isShuffled && !this.shuffleCycleStarted && this.currentTrack)
        this.chooseNext(this.currentTrack, false);
      return this.promoteRadioTrack(track, action, 'suggestion', 'direct_play');
    });
  }

  private promoteRadioTrack(track: Track, action: Action, intent: 'autoplay' | 'suggestion', skipReason?: SkipReason): Promise<boolean> {
    const picked = this.radio.take(track);
    if (!picked) return Promise.resolve(false);
    const entry = newEntry(picked);
    this.items = [...this.items, entry];
    this.recordAdded(action, [entry], this.items.length - 1, 'up_next', intent);
    return this.loadAndCommit(entry, action, 'up_next', true, 0, skipReason);
  }

  playPrevious(): Promise<boolean> {
    this.cancelPendingPlayback();
    const action = this.events.history.action('Previous track');
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (!current) return false;

      if (!(await this.refreshOffline())) return false;
      const tracks = this.queue.filter(isPlayable);
      const index = tracks.findIndex((track) => sameEntry(track, current));
      if (index < 0) return false;
      const repeat = this.repeatMode !== 'off';
      if (this.isShuffled) {
        const active = new Map(tracks.map((track) => [track.queueEntryId, track]));
        const trail = this.history.map((track) => {
          const occurrence = active.get(track.queueEntryId);
          return occurrence && sameTrack(track, occurrence) ? occurrence : null;
        });
        const historyIndex = trail.findLastIndex((track) =>
          track !== null && !sameEntry(track, current) && this.allowed(track));
        const previous = trail[historyIndex] ?? (repeat
          ? (this.shufflePool.findLast((track) => this.allowed(track) && active.has(track.queueEntryId))
            ?? this.firstAllowed(tracks.toReversed(), action))
          : undefined);
        if (!previous) return false;
        const loaded = await this.loadAndCommit(previous, action, 'previous', false, 0, 'previous');
        if (loaded && !sameEntry(current, previous)) {
          if (historyIndex >= 0) this.history = this.history.slice(0, historyIndex);
          this.shuffleCycleStarted = true;
          this.shufflePool = [current, ...this.shufflePool.filter((track) =>
            !sameEntry(track, current) && !sameEntry(track, previous))];
        }
        return loaded;
      }

      const previous = this.firstAllowed(tracks.slice(0, index).reverse(), action) ?? (repeat
        ? this.firstAllowed(tracks.slice(index).reverse(), action)
        : undefined);
      return previous ? this.loadAndCommit(previous, action, 'previous', false, 0, 'previous') : false;
    });
  }

  togglePlay(automatic = false): Promise<boolean> {
    if (!automatic && this.cancelPendingPlayback()) return Promise.resolve(false);
    return this.serialize(async () => {
      const action = this.events.history.action(automatic ? 'Restore playback' : 'Play or resume',
        automatic ? 'automatic' : 'user');
      const current = this.currentTrack;
      if (isPlayable(current)) {
        if (!player.isLoaded(current) || player.isFinished) {
          const loaded = await this.loadAndCommit(
            current,
            action,
            this.restored ? 'session_restore' : 'queue',
            false,
            player.isFinished && !player.error ? 0 : player.currentTime,
            automatic ? undefined : 'direct_play',
          );
          if (loaded || !automatic || !player.error || this.pendingActions > 1) return loaded;
          this.failedEntries.add(current.queueEntryId!);
          this.events.skip(action, this.queueId, current, 'playback_error');
          return this.advance(current, true, action);
        }
        const generation = this.generation;
        const playing = await player.togglePlay();
        if (generation !== this.generation) return false;
        if (playing && !this.events.sessionId) {
          const start = this.pendingStart;
          this.startPlayback(current, start?.action ?? action, start?.trigger ?? 'queue');
        }
        return playing;
      }

      if (!(await this.refreshOffline())) return false;
      const first = this.firstAllowed(this.queue.filter(isPlayable), action);
      if (!first) return false;
      return this.loadAndCommit(first, action, 'queue', true, 0, automatic ? undefined : 'direct_play');
    });
  }

  seek(seconds: number, expectedTrack: Track | null = this.currentTrack): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (!sameEntry(current, expectedTrack) || !isPlayable(current)) return false;
      return this.seekCurrent(current, seconds);
    });
  }

  private async seekCurrent(track: Track, seconds: number): Promise<boolean> {
    if (!Number.isFinite(seconds)) return false;
    if (player.isLoaded(track)) {
      if (!(await player.seek(seconds, trackIdentity(track)))) return false;
    } else {
      player.restorePosition(seconds);
    }
    this.checkpointEvents();
    return true;
  }

  get canPlay(): boolean {
    return this.queue.some(isPlayable);
  }
}

// The shell and newly loaded routes must keep the same queue during development.
export const queue: QueueStore = import.meta.hot?.data.queue ?? new QueueStore();

if (import.meta.hot) {
  import.meta.hot.data.queue = queue;
  import.meta.hot.accept((updated) => {
    if (updated) window.location.reload();
  });
}
