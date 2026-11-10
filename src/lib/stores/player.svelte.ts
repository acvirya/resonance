import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';

type AudioStatus = {
  position: number;
  is_playing: boolean;
  is_finished: boolean;
  file_path: string | null;
};

const POLL_INTERVAL_MS = 500;
const VOLUME_DEBOUNCE_MS = 75;

function isPlayable(track: Track | null | undefined): track is Track & { filePath: string } {
  return (
    !!track &&
    track.source === 'local' &&
    typeof track.filePath === 'string' &&
    track.filePath.trim().length > 0
  );
}

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Only handles the physical audio engine; no queue/navigation logic. */
export class PlayerStore {
  isPlaying = $state(false);
  isLoading = $state(false);
  currentTime = $state(0);
  volume = $state(80);
  error = $state<string | null>(null);

  private loadedPath: string | null = null;
  private ended = false;
  private revision = 0;
  private pendingCommands = 0;
  private commandTail: Promise<void> = Promise.resolve();
  private polling = false;
  private pollTimer: ReturnType<typeof setInterval> | null = null;
  private volumeTimer: ReturnType<typeof setTimeout> | null = null;
  private onTrackEnd: ((filePath: string) => void) | null = null;

  constructor() {
    if (typeof window !== 'undefined') {
      this.pollTimer = setInterval(() => void this.pollStatus(), POLL_INTERVAL_MS);
    }
  }

  dispose(): void {
    if (this.pollTimer !== null) clearInterval(this.pollTimer);
    if (this.volumeTimer !== null) clearTimeout(this.volumeTimer);
    this.pollTimer = null;
    this.volumeTimer = null;
    this.onTrackEnd = null;
  }

  setOnTrackEnd(callback: ((filePath: string) => void) | null): void {
    this.onTrackEnd = callback;
  }

  get isFinished(): boolean {
    return this.ended;
  }

  isLoaded(track: Track | null | undefined): boolean {
    return isPlayable(track) && this.loadedPath === track.filePath;
  }

  private reportError(context: string, error: unknown): void {
    this.error = `${context}: ${errorMessage(error)}`;
    console.error(this.error);
  }

  // All hardware commands are serialized, and stale polling results are discarded.
  private enqueue<T>(action: () => Promise<T>): Promise<T> {
    this.pendingCommands += 1;
    this.revision += 1;
    const result = this.commandTail.then(action);
    this.commandTail = result.then(
      () => {
        this.pendingCommands -= 1;
      },
      () => {
        this.pendingCommands -= 1;
      },
    );
    return result;
  }

  private async pollStatus(): Promise<void> {
    if (this.polling || this.pendingCommands > 0 || !this.loadedPath) return;

    const revision = this.revision;
    const path = this.loadedPath;
    this.polling = true;

    try {
      const status = await invoke<AudioStatus>('get_audio_status');
      if (
        this.pendingCommands > 0 ||
        this.revision !== revision ||
        path !== this.loadedPath ||
        status.file_path !== path
      )
        return;

      if (Number.isFinite(status.position)) {
        const position = Math.max(0, status.position);
        this.currentTime = status.is_finished ? Math.max(this.currentTime, position) : position;
      }

      if (status.is_finished) {
        const notify = this.isPlaying && !this.ended;
        this.ended = true;
        this.isPlaying = false;
        if (notify) this.onTrackEnd?.(path);
        return;
      }

      this.ended = false;
      this.isPlaying = status.is_playing;
    } catch (error) {
      this.reportError('Gagal membaca status audio', error);
    } finally {
      this.polling = false;
    }
  }

  /** Returns true ONLY when Rust successfully switched to this file. */
  loadTrack(track: Track): Promise<boolean> {
    if (!isPlayable(track)) {
      this.error = 'Track harus berupa file audio lokal dengan filePath valid.';
      return Promise.resolve(false);
    }

    this.isLoading = true;
    return this.enqueue(async () => {
      try {
        await invoke<void>('play_audio', {
          filePath: track.filePath,
          volume: this.volume / 100,
        });
        this.loadedPath = track.filePath;
        this.ended = false;
        this.currentTime = 0;
        this.isPlaying = true;
        this.error = null;
        return true;
      } catch (error) {
        // Rust prepares the new decoder before stopping the old one;
        // on failure retain the previous audio state and loadedPath.
        this.reportError('Gagal memutar audio', error);
        return false;
      } finally {
        this.isLoading = false;
      }
    });
  }

  /** Returns actual engine playing state. A finished track needs loadTrack(). */
  togglePlay(): Promise<boolean> {
    return this.enqueue(async () => {
      if (!this.loadedPath) return false;
      if (this.ended) return false;

      try {
        const playing = await invoke<boolean>('toggle_playback');
        this.isPlaying = playing;
        this.error = null;

        // The file may have ended between two status polls.
        if (!playing) {
          const status = await invoke<AudioStatus>('get_audio_status');
          if (status.file_path === this.loadedPath && status.is_finished) {
            this.ended = true;
          }
        }
        return playing;
      } catch (error) {
        this.reportError('Gagal mengubah playback', error);
        return this.isPlaying;
      }
    });
  }

  pause(): Promise<boolean> {
    if (this.isPlaying) {
      return this.togglePlay();
    }
    return Promise.resolve(false);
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
    }, VOLUME_DEBOUNCE_MS);
  }

  /** Guard the path so a queued seek cannot accidentally seek a different song. */
  seek(seconds: number, expectedPath: string | null = this.loadedPath): Promise<boolean> {
    return this.enqueue(async () => {
      if (
        !this.loadedPath ||
        this.loadedPath !== expectedPath ||
        this.ended ||
        !Number.isFinite(seconds)
      )
        return false;

      const target = Math.max(0, seconds);
      const previousTime = this.currentTime;
      this.currentTime = target;

      try {
        // Contract: seek_audio returns the actual new position as f64.
        const position = await invoke<number>('seek_audio', { seconds: target });
        this.currentTime = Number.isFinite(position) ? Math.max(0, position) : target;
        this.error = null;
        return true;
      } catch (error) {
        this.currentTime = previousTime;
        this.reportError('Gagal seek audio', error);
        return false;
      }
    });
  }
}

export const player = new PlayerStore();

if (import.meta.hot) {
  import.meta.hot.dispose(() => player.dispose());
}
