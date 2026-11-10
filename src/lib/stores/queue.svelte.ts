import { player } from '$lib/stores/player.svelte';
import type { Track } from '$lib/types/music';

export type RepeatMode = 'off' | 'queue' | 'one';

const HISTORY_LIMIT = 100;

function isPlayable(track: Track | null | undefined): track is Track & { filePath: string } {
  return (
    !!track &&
    track.source === 'local' &&
    typeof track.filePath === 'string' &&
    track.filePath.trim().length > 0
  );
}

function sameTrack(a: Track | null | undefined, b: Track | null | undefined): boolean {
  return !!a && !!b && a.id === b.id && a.source === b.source && a.filePath === b.filePath;
}

type NextChoice = {
  track: Track;
  fromUserQueue: boolean;
  remainingShufflePool?: Track[];
};

/** Owns navigation, Up Next, repeat, shuffle and history — never Rodio. */
export class QueueStore {
  currentTrack = $state.raw<Track | null>(null);
  queue = $state.raw<Track[]>([]);
  userQueue = $state.raw<Track[]>([]);
  isShuffled = $state(false);
  repeatMode = $state<RepeatMode>('off');
  isNavigating = $state(false);

  private history: Track[] = [];
  private shufflePool: Track[] = [];
  private shuffleCycleStarted = false;
  private navigationTail: Promise<void> = Promise.resolve();
  private pendingActions = 0;

  constructor() {
    player.setOnTrackEnd((filePath) => {
      void this.playNext(true, filePath);
    });
  }

  private serialize<T>(action: () => Promise<T>): Promise<T> {
    this.pendingActions += 1;
    this.isNavigating = true;
    const result = this.navigationTail.then(action);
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
    return this.queue.filter(isPlayable);
  }

  private updateMetadata(track: Track): Track {
    return this.queue.find((item) => sameTrack(item, track)) ?? track;
  }

  /** Library refresh: preserve playback, Up Next, history and shuffle progress. */
  setQueue(tracks: Track[], startTrack?: Track): void {
    this.queue = [...tracks];
    if (this.currentTrack) this.currentTrack = this.updateMetadata(this.currentTrack);
    this.userQueue = this.userQueue.map((track) => this.updateMetadata(track));
    this.history = this.history.map((track) => this.updateMetadata(track));

    // Keep the unplayed shuffled choices, but remove tracks no longer in library.
    this.shufflePool = this.shufflePool
      .map((track) => this.queue.find((item) => sameTrack(item, track)))
      .filter((track): track is Track => track !== undefined);

    if (startTrack) void this.playTrack(startTrack);
  }

  addToPlayNext(track: Track): void {
    if (isPlayable(track)) this.userQueue = [track, ...this.userQueue];
  }

  addToQueueEnd(track: Track): void {
    if (isPlayable(track)) this.userQueue = [...this.userQueue, track];
  }

  removeFromUpNext(index: number): void {
    if (!Number.isInteger(index) || index < 0 || index >= this.userQueue.length) return;
    this.userQueue = this.userQueue.filter((_, i) => i !== index);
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
    const tracks = this.playableQueue().filter((track) => !sameTrack(track, exclude));
    for (let i = tracks.length - 1; i > 0; i -= 1) {
      const j = Math.floor(Math.random() * (i + 1));
      [tracks[i], tracks[j]] = [tracks[j], tracks[i]];
    }
    return tracks;
  }

  /** Pure selection: don't consume an Up Next item before loadTrack succeeds. */
  private chooseNext(current: Track | null, automatic: boolean): NextChoice | null {
    const upNext = this.userQueue[0];
    if (upNext) return { track: upNext, fromUserQueue: true };

    const playable = this.playableQueue();
    if (playable.length === 0) return null;
    if (!current) return { track: playable[0], fromUserQueue: false };

    if (this.isShuffled) {
      let pool = this.shufflePool;
      if (pool.length === 0) {
        if (automatic && this.repeatMode === 'off' && this.shuffleCycleStarted) return null;
        pool = this.shuffledTracks(current);
      }
      if (pool.length === 0) {
        if (automatic && this.repeatMode === 'off') return null;
        return { track: current, fromUserQueue: false, remainingShufflePool: [] };
      }
      return {
        track: pool[0],
        fromUserQueue: false,
        remainingShufflePool: pool.slice(1),
      };
    }

    const index = playable.findIndex((track) => sameTrack(track, current));
    if (index < 0) return { track: playable[0], fromUserQueue: false };
    if (index < playable.length - 1) {
      return { track: playable[index + 1], fromUserQueue: false };
    }
    return automatic && this.repeatMode === 'off'
      ? null
      : { track: playable[0], fromUserQueue: false };
  }

  /** Commit metadata/history only after the audio engine reports success. */
  private async loadAndCommit(track: Track, recordHistory = true): Promise<boolean> {
    if (!isPlayable(track)) return false;
    const previous = this.currentTrack;
    const loaded = await player.loadTrack(track);
    if (!loaded) return false;

    if (recordHistory && previous && !sameTrack(previous, track)) {
      this.history.push(previous);
      if (this.history.length > HISTORY_LIMIT) this.history.shift();
    }
    this.currentTrack = track;
    return true;
  }

  playTrack(track: Track): Promise<boolean> {
    return this.serialize(async () => {
      const loaded = await this.loadAndCommit(track);
      if (loaded) {
        // Explicit selection starts a fresh shuffled cycle.
        this.shufflePool = [];
        this.shuffleCycleStarted = false;
      }
      return loaded;
    });
  }

  playNext(automatic = false, expectedFilePath?: string): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      // An automatic end event for an earlier song must never advance a newer song.
      if (automatic && (!current || current.filePath !== expectedFilePath || !player.isFinished))
        return false;

      if (automatic && this.repeatMode === 'one' && current) {
        return this.loadAndCommit(current, false);
      }

      const choice = this.chooseNext(current, automatic);
      if (!choice) return false; // At end of queue, Rodio is already stopped.

      const loaded = await this.loadAndCommit(choice.track);
      if (!loaded) return false;

      if (choice.fromUserQueue) {
        this.userQueue = this.userQueue.slice(1);
      } else if (this.isShuffled && choice.remainingShufflePool) {
        this.shufflePool = choice.remainingShufflePool;
        this.shuffleCycleStarted = true;
      }
      return true;
    });
  }

  playPrevious(): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (!current) return false;

      if (player.currentTime > 3) {
        if (player.isFinished || !player.isLoaded(current)) {
          return this.loadAndCommit(current, false);
        }
        return player.seek(0, current.filePath ?? null);
      }

      const historyTrack = this.history.at(-1);
      if (historyTrack) {
        const loaded = await this.loadAndCommit(historyTrack, false);
        if (loaded) {
          this.history.pop();
          if (this.isShuffled && !this.shufflePool.some((track) => sameTrack(track, current))) {
            this.shufflePool.unshift(current);
          }
        }
        return loaded;
      }

      if (!this.isShuffled) {
        const tracks = this.playableQueue();
        const index = tracks.findIndex((track) => sameTrack(track, current));
        if (index > 0) return this.loadAndCommit(tracks[index - 1], false);
      }

      if (player.isFinished || !player.isLoaded(current)) {
        return this.loadAndCommit(current, false);
      }
      return player.seek(0, current.filePath ?? null);
    });
  }

  /** Always called by the UI instead of player.togglePlay(). */
  togglePlay(): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (isPlayable(current)) {
        if (!player.isLoaded(current) || player.isFinished) {
          return this.loadAndCommit(current, false);
        }
        const playing = await player.togglePlay();
        // End-of-file can happen between polls and toggle invocation.
        if (!playing && player.isFinished) {
          return this.loadAndCommit(current, false);
        }
        return playing;
      }

      const first = this.chooseNext(null, false);
      if (!first) return false;
      const loaded = await this.loadAndCommit(first.track);
      if (loaded && first.fromUserQueue) this.userQueue = this.userQueue.slice(1);
      return loaded;
    });
  }

  /** Queue navigation lock makes seeks safe across a pending Next / Previous. */
  seek(seconds: number, expectedTrack: Track | null = this.currentTrack): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (!sameTrack(current, expectedTrack) || !isPlayable(current)) return false;
      if (!Number.isFinite(seconds)) return false;

      if (player.isFinished || !player.isLoaded(current)) {
        const loaded = await this.loadAndCommit(current, false);
        if (!loaded) return false;
      }
      return player.seek(seconds, current.filePath);
    });
  }

  get canPlay(): boolean {
    return (
      isPlayable(this.currentTrack) ||
      this.userQueue.some(isPlayable) ||
      this.queue.some(isPlayable)
    );
  }
}

export const queue = new QueueStore();

if (import.meta.hot) {
  import.meta.hot.dispose(() => player.setOnTrackEnd(null));
}
