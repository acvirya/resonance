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

export class QueueStore {
  currentTrack = $state.raw<Track | null>(null);
  queue = $state.raw<Track[]>([]);
  isShuffled = $state(false);
  repeatMode = $state<RepeatMode>('off');
  isDrawerOpen = $state(false);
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

  toggleDrawer(): void {
    this.isDrawerOpen = !this.isDrawerOpen;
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

  /** Memulai lagu dari All Tracks: bersihkan antrean lama dan set daftar baru */
  setQueue(tracks: Track[], startTrack?: Track): void {
    this.queue = [...tracks];
    this.history = [];
    this.shufflePool = [];
    this.shuffleCycleStarted = false;

    if (startTrack) {
      void this.playTrack(startTrack);
    }
  }

  /** Dipanggil saat user mengklik lagu di All Tracks: buat antrean baru dengan lagu ini */
  playTrackSolo(track: Track): Promise<boolean> {
    this.queue = [track];
    this.history = [];
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
    return this.playTrack(track);
  }

  /** Menyisipkan lagu tepat setelah lagu yang sedang aktif diputar */
  queueNext(track: Track): void {
    if (!isPlayable(track)) return;

    if (this.queue.length === 0 || !this.currentTrack) {
      this.queue = [track];
      void this.playTrack(track);
      return;
    }

    const currentIndex = this.queue.findIndex((t) => sameTrack(t, this.currentTrack));
    const insertAt = currentIndex >= 0 ? currentIndex + 1 : this.queue.length;

    const updated = [...this.queue];
    updated.splice(insertAt, 0, track);
    this.queue = updated;
  }

  /** Menambahkan lagu ke paling belakang antrean */
  queueLast(track: Track): void {
    if (!isPlayable(track)) return;

    if (this.queue.length === 0 || !this.currentTrack) {
      this.queue = [track];
      void this.playTrack(track);
      return;
    }

    this.queue = [...this.queue, track];
  }

  /** Hapus lagu tertentu dari antrean Playing Tracks */
  removeFromQueue(index: number): void {
    if (index < 0 || index >= this.queue.length) return;
    const target = this.queue[index];
    const isCurrent = sameTrack(target, this.currentTrack);

    this.queue = this.queue.filter((_, i) => i !== index);

    // Jika lagu yang dihapus sedang diputar, otomatis pindah ke lagu berikutnya
    if (isCurrent) {
      if (this.queue.length > 0) {
        void this.playNext(false);
      } else {
        this.currentTrack = null;
        player.pause();
      }
    }
  }

  clearQueue(): void {
    this.queue = [];
    this.currentTrack = null;
    this.history = [];
    this.shufflePool = [];
    player.pause();
  }

  moveTrack(fromIndex: number, toIndex: number): void {
    // Jika digeser ke posisi yang sama, abaikan
    if (fromIndex === toIndex || fromIndex + 1 === toIndex) return;
    const list = [...this.queue];
    const [moved] = list.splice(fromIndex, 1);
    if (!moved) return;
    const insertAt = toIndex > fromIndex ? toIndex - 1 : toIndex;
    list.splice(insertAt, 0, moved);
    this.queue = list;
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

  private chooseNext(current: Track | null, automatic: boolean): Track | null {
    const playable = this.playableQueue();
    if (playable.length === 0) return null;
    if (!current) return playable[0];

    // Mode Shuffle
    if (this.isShuffled) {
      if (this.shufflePool.length === 0) {
        if (automatic && this.repeatMode === 'off' && this.shuffleCycleStarted) return null;
        this.shufflePool = this.shuffledTracks(current);
      }
      if (this.shufflePool.length === 0) {
        return this.repeatMode === 'off' && automatic ? null : current;
      }
      return this.shufflePool.shift() ?? null;
    }

    // Urutan Sekuensial Normal
    const index = playable.findIndex((track) => sameTrack(track, current));
    if (index < 0) return playable[0];

    if (index < playable.length - 1) {
      return playable[index + 1];
    }

    // MENTOK DI UJUNG ANTREAN:
    // Jika repeat off -> berhenti (null).
    // Jika repeat queue -> ulang dari awal (playable[0]).
    return this.repeatMode === 'queue' || !automatic ? playable[0] : null;
  }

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
        this.shufflePool = [];
        this.shuffleCycleStarted = false;
      }
      return loaded;
    });
  }

  playNext(automatic = false, expectedFilePath?: string): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (automatic && (!current || current.filePath !== expectedFilePath || !player.isFinished)) {
        return false;
      }

      // Repeat One: Putar ulang lagu ini dari detik ke-0
      if (automatic && this.repeatMode === 'one' && current) {
        return this.loadAndCommit(current, false);
      }

      const nextTrack = this.chooseNext(current, automatic);
      if (!nextTrack) {
        // Antrean habis dan repeat mode off -> stop
        player.pause();
        return false;
      }

      return this.loadAndCommit(nextTrack);
    });
  }

  playPrevious(): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (!current) return false;

      if (player.currentTime > 3) {
        return player.seek(0, current.filePath ?? null);
      }

      const historyTrack = this.history.at(-1);
      if (historyTrack) {
        const loaded = await this.loadAndCommit(historyTrack, false);
        if (loaded) this.history.pop();
        return loaded;
      }

      const tracks = this.playableQueue();
      const index = tracks.findIndex((track) => sameTrack(track, current));
      if (index > 0) {
        return this.loadAndCommit(tracks[index - 1], false);
      } else if (this.repeatMode === 'queue' && tracks.length > 0) {
        return this.loadAndCommit(tracks[tracks.length - 1], false);
      }

      return player.seek(0, current.filePath ?? null);
    });
  }

  togglePlay(): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (isPlayable(current)) {
        if (!player.isLoaded(current) || player.isFinished) {
          return this.loadAndCommit(current, false);
        }
        return player.togglePlay();
      }

      const first = this.playableQueue()[0];
      if (!first) return false;
      return this.loadAndCommit(first);
    });
  }

  seek(seconds: number, expectedTrack: Track | null = this.currentTrack): Promise<boolean> {
    return this.serialize(async () => {
      const current = this.currentTrack;
      if (!sameTrack(current, expectedTrack) || !isPlayable(current)) return false;
      return player.seek(seconds, current.filePath);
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
