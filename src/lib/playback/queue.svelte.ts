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

export type RepeatMode = 'off' | 'queue' | 'one';

const HISTORY_LIMIT = 100;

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
  private pendingActions = 0;
  private generation = 0;
  private loadingEntry: Track | null = null;
  private offlineSources = new Set<string>();
  private failedEntries = new Set<string>();
  private unavailableSources = new Set<string>();
  private rememberChange(label: string): void {
    const items = this.queue,
      current = this.currentTrack,
      history = this.history,
      radioSeed = this.radio.seedId;
    const position = player.currentTime;
    undo.record(label, async () => {
      this.generation++;
      const interrupted = this.loadingEntry !== null;
      const activePosition = player.currentTime;
      // Cancel a resolving source before restoring the snapshot. It must not start
      // later and replace the audio while the queue still points to another entry.
      const stopped = interrupted ? player.stop() : undefined;
      const refresh = (track: Track): Track => ({
        ...library.snapshot(track),
        queueEntryId: track.queueEntryId,
      });
      this.queue = items.map(refresh);
      if (this.radio.seedId !== radioSeed) this.radio.reset(radioSeed);
      this.history = history.map(refresh);
      this.shufflePool = [];
      this.shuffleCycleStarted = false;
      this.failedEntries.clear();
      this.unavailableSources.clear();
      if (!this.currentTrack || !this.queue.some((track) => sameEntry(track, this.currentTrack))) {
        await (stopped ?? player.stop());
        this.currentTrack = current ? refresh(current) : null;
        player.restorePosition(position);
      } else if (interrupted) {
        await stopped;
        player.restorePosition(activePosition);
      }
    });
  }
  private allowed(track: Track): boolean {
    return (
      this.available(track) &&
      !this.failedEntries.has(track.queueEntryId ?? '') &&
      !this.unavailableSources.has(trackIdentity(track))
    );
  }
  reportFailure(track: Track, error: unknown): void {
    const failure = sourceFailure(error);
    this.failedEntries.add(track.queueEntryId!);
    if (['private', 'deleted', 'restricted'].includes(failure.code))
      this.unavailableSources.add(trackIdentity(track));
    toasts.show(`${track.title}: ${failure.message}`, 'error', [
      {
        label: 'Retry',
        run: async () => {
          this.failedEntries.delete(track.queueEntryId!);
          this.unavailableSources.delete(trackIdentity(track));
          await this.playTrack(track);
        },
      },
      {
        label: 'Skip',
        run: () =>
          this.serialize(async () => {
            if (!(await this.refreshOffline([track, ...this.radio.suggestions]))) return false;
            return this.advance(track, true);
          }),
      },
    ]);
  }
  private async refreshOffline(extra: (Track | null)[] = []): Promise<boolean> {
    if (connectivity.online) return true;
    const generation = this.generation;
    const ids = [...this.queue, ...extra].filter(isPlayable).map((track) => track.youtubeId!);
    const available = await readOfflineSources(ids);
    if (generation !== this.generation || !available) return false;
    this.offlineSources = available;
    return true;
  }
  private available(track: Track): boolean {
    return connectivity.online || this.offlineSources.has(track.youtubeId ?? '');
  }

  constructor(readonly radio = new RadioQueue()) {
    player.setOnTrackEnd((filePath) => {
      void this.playNext(true, filePath);
    });
  }

  get sessionHistory(): Track[] {
    return this.history;
  }

  /** A late startup read must never replace an action already taken by the user. */
  restoreSession(tracks: Track[], saved: PlaybackCheckpoint): boolean {
    if (this.generation !== 0 || this.currentTrack || this.queue.length) return false;
    this.generation++;
    const current = saved.currentTrack;
    const restored = saved.queueEmpty ? [] : tracks;
    // The active checkpoint may already contain newer native metadata than the queue chunks.
    this.queue = current
      ? restored.map((item) =>
          sameTrack(item, current) ? { ...item, ...current, queueEntryId: item.queueEntryId } : item,
        )
      : restored;
    if (
      current &&
      !this.queue.some((track) =>
        current.queueEntryId ? sameEntry(track, current) : sameTrack(track, current),
      )
    )
      this.queue = [...this.queue, current];
    this.currentTrack = current;
    this.history = entries(saved.history);
    this.isShuffled = saved.isShuffled;
    this.repeatMode = saved.repeatMode;
    if (this.queue.length && saved.radio) this.radio.restore(saved.radio, current);
    player.setVolume(saved.volume);
    const duration = saved.currentTrack?.duration ?? 0;
    player.restorePosition(
      duration > 0 ? Math.min(saved.currentTime, duration) : saved.currentTime,
    );
    return true;
  }

  toggleDrawer(): void {
    this.isDrawerOpen = !this.isDrawerOpen;
  }

  private serialize(action: () => Promise<boolean>): Promise<boolean> {
    const generation = this.generation;
    this.pendingActions += 1;
    this.isNavigating = true;
    const result = this.navigationTail.then(() =>
      generation === this.generation ? action() : false,
    );
    this.navigationTail = result.then(
      () => {
        this.pendingActions -= 1;
        this.isNavigating = this.pendingActions > 0;
      },
      () => {
        this.pendingActions -= 1;
        this.isNavigating = this.pendingActions > 0;
      },
    );
    return result;
  }

  private playableQueue(): Track[] {
    return this.queue.filter((track) => isPlayable(track) && this.allowed(track));
  }

  /** Memulai lagu dari Collections: bersihkan antrean lama dan set daftar baru */
  setQueue(tracks: Track[], startTrack?: Track): void {
    const seed = isPlayable(startTrack) ? startTrack : tracks.find(isPlayable);
    this.replaceQueue(tracks, seed?.youtubeId ?? null);
    if (startTrack) void this.playTrack(startTrack);
  }

  private replaceQueue(tracks: Track[], seed: string | null = null): void {
    this.generation += 1;
    if (this.loadingEntry) void player.stop();
    this.radio.reset(null);
    this.queue = tracks.map(newEntry);
    this.failedEntries.clear();
    this.unavailableSources.clear();
    this.history = [];
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
    if (seed) this.radio.reset(seed);
  }

  playAll(tracks: Track[]): void {
    const playable = tracks.filter(isPlayable);
    if (!playable.length) return;
    this.replaceQueue(playable);
    void this.serialize(async () => {
      if (!(await this.refreshOffline())) return false;
      const available = this.playableQueue();
      if (available.length < playable.length)
        toasts.show('Offline mode skipped tracks without saved audio.', 'info');
      if (!available.length) {
        await player.pause();
        return false;
      }
      const first = available[this.isShuffled ? Math.floor(Math.random() * available.length) : 0];
      this.radio.reset(first.youtubeId!);
      return this.loadAndCommit(first);
    });
  }

  private insertionAnchor(): Track | null {
    // The first play can still be resolving when the user queues another song.
    return this.loadingEntry ?? this.currentTrack ?? (this.isNavigating ? this.queue[0] : null);
  }

  queueMany(tracks: Track[], position: 'next' | 'last'): void {
    const playable = tracks.filter(isPlayable).map(newEntry);
    if (!playable.length) return;
    rememberAnalysisInteraction(playable.map((track) => track.youtubeId));
    this.rememberChange('Add playlist to queue');
    const anchor = this.insertionAnchor();
    if (!this.queue.length || !anchor) {
      this.playAll(playable);
      return;
    }
    const index = this.queue.findIndex((t) => sameEntry(t, anchor));
    const insertAt = position === 'next' && index >= 0 ? index + 1 : this.queue.length;
    this.queue = [...this.queue.slice(0, insertAt), ...playable, ...this.queue.slice(insertAt)];
    // Rebuild the remaining shuffle cycle to include newly queued tracks.
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
  }

  /** Dipanggil saat user mengklik lagu di Collections: buat antrean baru dengan lagu ini */
  playTrackSolo(track: Track): Promise<boolean> {
    this.replaceQueue([track], isPlayable(track) ? track.youtubeId! : null);
    return this.playTrack(track);
  }

  /** Menyisipkan lagu tepat setelah lagu yang sedang aktif diputar */
  queueNext(track: Track): void {
    if (!isPlayable(track)) return;
    rememberAnalysisInteraction([track.youtubeId]);
    this.rememberChange('Queue next');
    track = newEntry(track);

    const anchor = this.insertionAnchor();
    if (!this.queue.length || !anchor) {
      void this.playTrackSolo(track);
      return;
    }

    const currentIndex = this.queue.findIndex((t) => sameEntry(t, anchor));
    const insertAt = currentIndex >= 0 ? currentIndex + 1 : this.queue.length;

    const updated = [...this.queue];
    updated.splice(insertAt, 0, track);
    this.queue = updated;
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
  }

  /** Menambahkan lagu ke paling belakang antrean */
  queueLast(track: Track): void {
    if (!isPlayable(track)) return;
    rememberAnalysisInteraction([track.youtubeId]);
    this.rememberChange('Queue last');
    track = newEntry(track);

    if (!this.queue.length || !this.insertionAnchor()) {
      void this.playTrackSolo(track);
      return;
    }

    this.queue = [...this.queue, track];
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
    this.rememberChange('Remove from queue');
    const isCurrent = this.currentTrack && removed(this.currentTrack);
    const isLoading = this.loadingEntry && removed(this.loadingEntry);
    // Removing an unrelated occurrence must not invalidate an in-flight Next.
    if (isCurrent || isLoading) {
      this.generation += 1;
      if (this.loadingEntry) void player.stop();
    }

    this.queue = items.filter((track) => !removed(track));
    if (this.queue.length === 0) this.radio.reset(null);
    this.shufflePool = this.shufflePool.filter((track) => !removed(track));

    // Jika lagu yang dihapus sedang diputar, otomatis pindah ke lagu berikutnya
    if (isCurrent || isLoading) {
      const index = items.findIndex((track) =>
        sameEntry(track, isLoading ? this.loadingEntry : this.currentTrack),
      );
      const successor = items.slice(index + 1).find((track) => !removed(track)) ?? this.queue.at(-1);
      if (successor) {
        void this.playTrack(successor);
      } else {
        this.currentTrack = null;
        void player.stop();
      }
    }
  }

  clearQueue(): void {
    if (this.queue.length) this.rememberChange('Clear queue');
    this.generation += 1;
    this.radio.reset(null);
    this.queue = [];
    this.currentTrack = null;
    this.history = [];
    this.shufflePool = [];
    void player.stop();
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
    this.rememberChange('Reorder queue');
    const list = [...this.queue];
    const [moved] = list.splice(fromIndex, 1);
    if (!moved) return;
    const insertAt = toIndex > fromIndex ? toIndex - 1 : toIndex;
    list.splice(insertAt, 0, moved);
    this.queue = list;
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
  }

  toggleShuffle(): void {
    this.isShuffled = !this.isShuffled;
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
  }

  cycleRepeat(): void {
    this.repeatMode =
      this.repeatMode === 'off' ? 'queue' : this.repeatMode === 'queue' ? 'one' : 'off';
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
      this.chooseNext(this.currentTrack, true, false) ??
      this.nextRadioTrack() ??
      null
    );
  }

  private repeatTarget(track: Track | null): Track | null {
    return this.repeatMode === 'one' && track && this.allowed(track) ? track : null;
  }

  private nextRadioTrack(): Track | undefined {
    if (this.repeatMode === 'off')
      return this.radio.suggestions.find((track) => this.allowed(track));
  }
  private chooseNext(current: Track | null, automatic: boolean, consume = true): Track | null {
    const playable = this.playableQueue();
    if (playable.length === 0) return null;
    if (!current) return playable[0];

    // Mode Shuffle
    if (this.isShuffled) {
      this.shufflePool = this.shufflePool.filter((track) => this.allowed(track));
      if (this.shufflePool.length === 0) {
        if (this.repeatMode === 'off' && this.shuffleCycleStarted) return null;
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
    const ordered = this.queue.filter(isPlayable);
    const index = ordered.findIndex((track) => sameEntry(track, current));
    if (index < 0) return playable[0];
    const next = ordered.slice(index + 1).find((track) => this.allowed(track));
    if (next) return next;

    return this.repeatMode === 'queue' || (this.repeatMode === 'one' && !automatic)
      ? playable[0]
      : null;
  }

  private async loadAndCommit(track: Track, recordHistory = true, startAt = 0): Promise<boolean> {
    if (!isPlayable(track)) return false;
    const generation = this.generation;
    if (!connectivity.online) {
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
        toasts.show('Offline mode skipped tracks without saved audio.', 'info');
        return false;
      }
    }
    if (this.radio.mode === 'radio' && !this.radio.seedId && this.queue.length)
      this.radio.reset((this.queue.find(isPlayable) ?? track).youtubeId!);
    const previous = this.currentTrack;
    const requestedEntry = this.items.find((item) => sameEntry(item, track)) ?? track;
    // A catalogue edit replaces the entry object even when the occurrence ID stays the same.
    const metadata =
      track.source === 'youtube' && connectivity.online
        ? invoke<Track>('online_metadata', { youtubeId: track.youtubeId }).catch(() => null)
        : Promise.resolve(null);
    this.loadingEntry = track;
    let loaded: boolean;
    try {
      loaded = await player.loadTrack(track, startAt);
    } finally {
      this.loadingEntry = null;
    }
    if (!loaded && generation === this.generation && player.error)
      this.reportFailure(track, player.failure ?? player.error);
    if (!loaded || generation !== this.generation) return false;

    if (recordHistory && previous && !sameEntry(previous, track)) {
      this.history = [...this.history, previous].slice(-HISTORY_LIMIT);
    }
    this.currentTrack = track;
    this.radio.recordPlayed(track);
    library.recordPlay(track);
    void metadata.then((updated) => {
      if (
        !updated ||
        generation !== this.generation ||
        !sameTrack(updated, track) ||
        this.currentTrack !== requestedEntry
      )
        return;
      this.refreshTracks((item) => (sameTrack(item, updated) ? updated : item));
      library.replaceTrack(updated);
      online.replaceTrack(updated);
      playlists.replaceTrack(updated);
    });
    return true;
  }

  playTrack(track: Track): Promise<boolean> {
    track =
      this.queue.find((item) =>
        track.queueEntryId ? sameEntry(item, track) : sameTrack(item, track),
      ) ?? newEntry(track);
    this.failedEntries.delete(track.queueEntryId!);
    this.unavailableSources.delete(trackIdentity(track));
    return this.serialize(async () => {
      const loaded = await this.loadAndCommit(track);
      if (loaded) {
        this.shufflePool = [];
        this.shuffleCycleStarted = false;
      }
      return loaded;
    });
  }

  playNext(automatic = false, expectedFilePath?: string): Promise<boolean> {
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

      const radioTracks = this.repeatMode === 'off' ? this.radio.suggestions : [];
      if (!(await this.refreshOffline([current, ...radioTracks]))) return false;
      if (
        !connectivity.online &&
        this.queue.some((track) => isPlayable(track) && !this.available(track))
      )
        toasts.show('Offline mode skipped tracks without saved audio.', 'info');
      return this.advance(current, automatic);
    });
  }

  private async advance(current: Track | null, automatic: boolean, retries = 25): Promise<boolean> {
    const initialGeneration = this.generation;
    const repeated = automatic ? this.repeatTarget(current) : null;
    const next = repeated ?? this.chooseNext(current, automatic);
    if (next) {
      const loaded = await this.loadAndCommit(next, !repeated);
      if (loaded || !automatic || initialGeneration !== this.generation ||
        (connectivity.online && this.radio.mode !== 'offline')) return loaded;
      if (!(await this.refreshOffline([next, ...this.radio.suggestions]))) return false;
      this.failedEntries.add(next.queueEntryId!);
      if (retries > 0) return this.advance(next, true, retries - 1);
      await player.pause();
      return false;
    }
    if (current && this.repeatMode === 'off') {
      this.radio.prepareLocal(current, true);
      if (!(await this.refreshOffline(this.radio.suggestions))) return false;
      const recommendation = this.nextRadioTrack();
      if (recommendation) return this.tryRecommendation(recommendation, initialGeneration);
      if (connectivity.online || this.radio.mode === 'offline') {
        const generation = this.generation;
        const wasFinished = player.isFinished;
        await this.radio.waitForNext();
        if (
          generation !== this.generation ||
          this.pendingActions > 1 ||
          (wasFinished && !player.isFinished)
        )
          return false;
        // The queue or repeat mode may have changed while waiting for a radio page.
        if (!(await this.refreshOffline(this.radio.suggestions))) return false;
        const repeated = automatic ? this.repeatTarget(current) : null;
        if (repeated) return this.loadAndCommit(repeated, false);
        const upcoming = this.chooseNext(current, automatic);
        if (upcoming) return this.loadAndCommit(upcoming);
        const refreshed = this.nextRadioTrack();
        if (refreshed) return this.tryRecommendation(refreshed, initialGeneration);
      }
    }
    await player.pause();
    return false;
  }

  private async tryRecommendation(track: Track, generation: number): Promise<boolean> {
    const loaded = await this.promoteRadioTrack(track);
    if (loaded || this.radio.mode !== 'offline' || this.generation !== generation) return loaded;
    this.unavailableSources.add(trackIdentity(track));
    // A failed stream can coincide with the system switching offline. Re-check durable audio.
    if (!connectivity.online) await this.radio.waitForNext();
    if (this.generation !== generation || this.radio.mode !== 'offline' || this.pendingActions > 1)
      return false;
    if (!(await this.refreshOffline(this.radio.suggestions))) return false;
    const next = this.nextRadioTrack();
    if (next) return this.tryRecommendation(next, generation);
    this.radio.prepareLocal(track, true);
    await player.pause();
    return false;
  }

  playRadioTrack(track: Track): Promise<boolean> {
    return this.serialize(() => {
      if (this.isShuffled && !this.shuffleCycleStarted && this.currentTrack)
        this.chooseNext(this.currentTrack, true, false);
      return this.promoteRadioTrack(track);
    });
  }

  private promoteRadioTrack(track: Track): Promise<boolean> {
    const picked = this.radio.take(track);
    if (!picked) return Promise.resolve(false);
    const entry = newEntry(picked);
    this.items = [...this.items, entry];
    return this.loadAndCommit(entry);
  }

  playPrevious(): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (!current) return false;

      if (player.currentTime > 3) {
        return player.seek(0, trackIdentity(current));
      }

      if (!(await this.refreshOffline(this.history))) return false;
      const historyIndex = this.history.findLastIndex((track) => this.allowed(track));
      const historyTrack = this.history[historyIndex];
      if (historyTrack) {
        const loaded = await this.loadAndCommit(historyTrack, false);
        if (loaded) this.history = this.history.slice(0, historyIndex);
        return loaded;
      }

      const tracks = this.playableQueue();
      const index = tracks.findIndex((track) => sameEntry(track, current));
      if (index > 0) {
        return this.loadAndCommit(tracks[index - 1], false);
      } else if (this.repeatMode === 'queue' && tracks.length > 0) {
        return this.loadAndCommit(tracks[tracks.length - 1], false);
      }

      return player.seek(0, trackIdentity(current));
    });
  }

  togglePlay(): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (isPlayable(current)) {
        if (!player.isLoaded(current) || player.isFinished) {
          return this.loadAndCommit(
            current,
            false,
            player.isFinished && !player.error ? 0 : player.currentTime,
          );
        }
        return player.togglePlay();
      }

      if (!(await this.refreshOffline())) return false;
      const first = this.playableQueue()[0];
      if (!first) return false;
      return this.loadAndCommit(first);
    });
  }

  seek(seconds: number, expectedTrack: Track | null = this.currentTrack): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (!sameEntry(current, expectedTrack) || !isPlayable(current)) return false;
      if (!player.isLoaded(current)) {
        if (!Number.isFinite(seconds)) return false;
        player.restorePosition(seconds);
        return true;
      }
      return player.seek(seconds, trackIdentity(current));
    });
  }

  get canPlay(): boolean {
    return this.queue.some(isPlayable);
  }
}

export const queue = new QueueStore();

if (import.meta.hot) {
  import.meta.hot.dispose(() => player.setOnTrackEnd(null));
}
