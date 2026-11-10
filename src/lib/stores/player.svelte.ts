import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';

export type RepeatMode = 'off' | 'queue' | 'one';

type AudioStatus = {
  position: number;
  is_playing: boolean;
  is_finished: boolean;
  file_path: string | null;
};

type LoadOptions = {
  recordHistory?: boolean;
  preserveShuffle?: boolean;
};

const POLL_INTERVAL = 500;
const VOLUME_DEBOUNCE = 75;
const HISTORY_LIMIT = 100;

function isPlayable(track: Track | null | undefined): track is Track & { filePath: string } {
  return (
    !!track &&
    track.source === 'local' &&
    typeof track.filePath === 'string' &&
    track.filePath.trim().length > 0
  );
}

function sameTrack(a: Track, b: Track): boolean {
  return a.id === b.id && a.source === b.source && a.filePath === b.filePath;
}

function describeError(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export class PlayerStore {
  currentTrack = $state.raw<Track | null>(null);
  queue = $state.raw<Track[]>([]);
  isPlaying = $state(false);
  isLoading = $state(false);
  currentTime = $state(0);
  volume = $state(80);
  isShuffled = $state(false);
  repeatMode = $state<RepeatMode>('off');
  error = $state<string | null>(null);

  private loadedPath: string | null = null;
  private ended = false;
  private revision = 0;
  private pendingCommands = 0;
  private commandTail: Promise<void> = Promise.resolve();
  private polling = false;
  private pollTimer: ReturnType<typeof setInterval> | null = null;
  private volumeTimer: ReturnType<typeof setTimeout> | null = null;
  private history: Track[] = [];
  private shufflePool: Track[] = [];
  private shuffleCycleStarted = false;

  constructor() {
    if (typeof window !== 'undefined') {
      this.pollTimer = setInterval(() => void this.pollStatus(), POLL_INTERVAL);
    }
  }

  dispose(): void {
    if (this.pollTimer !== null) clearInterval(this.pollTimer);
    if (this.volumeTimer !== null) clearTimeout(this.volumeTimer);
    this.pollTimer = null;
    this.volumeTimer = null;
  }

  // Sumber data tetap berasal dari halaman/library tracks.
  setQueue(tracks: Track[]): void {
    this.queue = [...tracks];
    this.history = [];
    this.resetShuffle();
    this.revision++;
  }

  toggleShuffle(): void {
    this.isShuffled = !this.isShuffled;
    this.resetShuffle();
  }

  cycleRepeat(): void {
    this.repeatMode =
      this.repeatMode === 'off' ? 'queue' : this.repeatMode === 'queue' ? 'one' : 'off';
  }

  private resetShuffle(): void {
    this.shufflePool = [];
    this.shuffleCycleStarted = false;
  }

  private playableQueue(): Track[] {
    return this.queue.filter(isPlayable);
  }

  private reportError(context: string, error: unknown): void {
    const message = `${context}: ${describeError(error)}`;
    this.error = message;
    console.error(message);
  }

  // Serialisasi seluruh perintah kontrol; polling ditahan selama ada perintah.
  private enqueue(action: () => Promise<void>): Promise<void> {
    this.pendingCommands++;
    this.revision++;

    const task = this.commandTail.then(action);
    const settled = task
      .catch((error: unknown) => this.reportError('Operasi audio gagal', error))
      .finally(() => {
        this.pendingCommands--;
      });

    this.commandTail = settled;
    return settled;
  }

  private async pollStatus(): Promise<void> {
    if (this.polling || this.pendingCommands > 0 || !this.currentTrack || !this.loadedPath) return;

    const track = this.currentTrack;
    const revision = this.revision;
    this.polling = true;

    try {
      const status = await invoke<AudioStatus>('get_audio_status');
      if (
        this.pendingCommands > 0 ||
        this.revision !== revision ||
        this.currentTrack !== track ||
        this.loadedPath !== status.file_path
      ) {
        return;
      }

      if (status.is_finished) {
        this.ended = true;
        this.currentTime = Math.max(
          this.currentTime,
          Number.isFinite(status.position) ? Math.max(0, status.position) : 0,
        );
        const shouldAdvance = this.isPlaying;
        this.isPlaying = false;
        if (shouldAdvance) void this.playNext(true);
        return;
      }

      this.ended = false;
      if (Number.isFinite(status.position)) {
        this.currentTime = Math.max(0, status.position);
      }
      this.isPlaying = status.is_playing;
    } catch (error) {
      // Error polling tidak menghapus track atau menghentikan audio.
      this.reportError('Gagal membaca status audio', error);
    } finally {
      this.polling = false;
    }
  }

  private async loadTrack(track: Track, options: LoadOptions = {}): Promise<void> {
    if (!isPlayable(track)) {
      this.error = 'Track harus berasal dari file lokal dengan filePath yang valid.';
      return;
    }

    const { recordHistory = true, preserveShuffle = false } = options;
    const previousTrack = this.currentTrack;
    this.isLoading = true;
    this.error = null;

    try {
      await invoke<void>('play_audio', {
        filePath: track.filePath,
        volume: this.volume / 100,
      });

      // Commit state hanya setelah Rust berhasil memuat track.
      this.currentTrack = track;
      this.loadedPath = track.filePath;
      this.currentTime = 0;
      this.isPlaying = true;
      this.ended = false;

      if (recordHistory && previousTrack && !sameTrack(previousTrack, track)) {
        this.history.push(previousTrack);
        if (this.history.length > HISTORY_LIMIT) this.history.shift();
      }
      if (!preserveShuffle) this.resetShuffle();
    } catch (error) {
      this.reportError('Gagal memutar audio', error);
    } finally {
      this.isLoading = false;
    }
  }

  playTrack(track: Track): Promise<void> {
    return this.enqueue(() => this.loadTrack(track));
  }

  togglePlay(): Promise<void> {
    return this.enqueue(async () => {
      // Jika currentTrack hanya metadata invalid, fallback ke queue yang bisa diputar.
      const track = isPlayable(this.currentTrack) ? this.currentTrack : this.playableQueue()[0];
      if (!track) return;

      if (!isPlayable(track)) {
        this.error = 'Track tidak memiliki file audio lokal yang valid.';
        return;
      }

      if (this.loadedPath !== track.filePath || this.ended) {
        await this.loadTrack(track, { recordHistory: false, preserveShuffle: true });
        return;
      }

      try {
        const wasPlaying = this.isPlaying;
        const playing = await invoke<boolean>('toggle_playback');

        if (!playing && !wasPlaying) {
          const status = await invoke<AudioStatus>('get_audio_status');
          if (status.is_finished) {
            this.ended = true;
            await this.loadTrack(track, { recordHistory: false, preserveShuffle: true });
            return;
          }
        }

        this.isPlaying = playing;
        this.error = null;
      } catch (error) {
        this.reportError('Gagal mengubah playback', error);
      }
    });
  }

  setVolume(newVolume: number): void {
    if (!Number.isFinite(newVolume)) return;
    this.volume = Math.round(Math.max(0, Math.min(100, newVolume)));
    if (typeof window === 'undefined') return;

    if (this.volumeTimer !== null) clearTimeout(this.volumeTimer);
    this.volumeTimer = setTimeout(() => {
      this.volumeTimer = null;
      void this.enqueue(async () => {
        try {
          await invoke<void>('set_audio_volume', { volume: this.volume / 100 });
        } catch (error) {
          this.reportError('Gagal mengatur volume', error);
        }
      });
    }, VOLUME_DEBOUNCE);
  }

  private async seekInternal(seconds: number): Promise<void> {
    const track = this.currentTrack;
    if (!isPlayable(track) || !Number.isFinite(seconds)) return;

    const duration =
      Number.isFinite(track.duration) && track.duration > 0 ? track.duration : Infinity;
    const target = Math.min(duration, Math.max(0, seconds));
    const previousTime = this.currentTime;

    if (this.loadedPath !== track.filePath || this.ended) {
      await this.loadTrack(track, { recordHistory: false, preserveShuffle: true });
      if (this.loadedPath !== track.filePath || this.ended) return;
    }

    this.currentTime = target;
    try {
      const position = await invoke<number>('seek_audio', { seconds: target });
      this.currentTime = Number.isFinite(position) ? Math.max(0, position) : target;
      this.error = null;
    } catch (error) {
      this.currentTime = previousTime;
      this.reportError('Gagal seek audio', error);
    }
  }

  seek(seconds: number): Promise<void> {
    return this.enqueue(() => this.seekInternal(seconds));
  }

  private refillShufflePool(current: Track): void {
    const remaining = this.playableQueue().filter((track) => !sameTrack(track, current));
    for (let i = remaining.length - 1; i > 0; i--) {
      const j = Math.floor(Math.random() * (i + 1));
      [remaining[i], remaining[j]] = [remaining[j], remaining[i]];
    }
    this.shufflePool = remaining;
    this.shuffleCycleStarted = true;
  }

  private chooseNext(current: Track, automatic: boolean): Track | null {
    const tracks = this.playableQueue();
    if (tracks.length === 0) return null;

    if (this.isShuffled) {
      if (!this.shuffleCycleStarted) this.refillShufflePool(current);
      if (this.shufflePool.length === 0) {
        if (automatic && this.repeatMode === 'off') return null;
        this.refillShufflePool(current);
      }
      return this.shufflePool.shift() ?? (automatic && this.repeatMode === 'off' ? null : current);
    }

    const index = tracks.findIndex((track) => sameTrack(track, current));
    if (index === -1) return tracks[0];
    if (index < tracks.length - 1) return tracks[index + 1];
    return automatic && this.repeatMode === 'off' ? null : tracks[0];
  }

  playNext(automatic = false): Promise<void> {
    return this.enqueue(async () => {
      const current = this.currentTrack;
      if (!current) {
        const first = this.playableQueue()[0];
        if (first) await this.loadTrack(first);
        return;
      }

      if (automatic && this.repeatMode === 'one') {
        await this.loadTrack(current, { recordHistory: false, preserveShuffle: true });
        return;
      }

      const next = this.chooseNext(current, automatic);
      if (next) {
        await this.loadTrack(next, { preserveShuffle: true });
      } else {
        this.isPlaying = false;
      }
    });
  }

  playPrevious(): Promise<void> {
    return this.enqueue(async () => {
      const current = this.currentTrack;
      if (!current) return;

      if (this.currentTime > 3 && !this.ended) {
        await this.seekInternal(0);
        return;
      }

      let previous: Track | undefined;
      if (this.isShuffled) {
        previous = this.history.pop();
        if (previous && !this.shufflePool.some((track) => sameTrack(track, current))) {
          this.shufflePool.unshift(current);
        }
      } else {
        const tracks = this.playableQueue();
        const index = tracks.findIndex((track) => sameTrack(track, current));
        if (index > 0) previous = tracks[index - 1];
      }

      if (previous) {
        await this.loadTrack(previous, { recordHistory: false, preserveShuffle: true });
      } else if (this.ended) {
        await this.loadTrack(current, { recordHistory: false, preserveShuffle: true });
      } else {
        await this.seekInternal(0);
      }
    });
  }
}

export const player = new PlayerStore();

// Hindari beberapa interval ketika modul di-hot-reload saat development.
if (import.meta.hot) {
  import.meta.hot.dispose(() => player.dispose());
}
