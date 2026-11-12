import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import { isPlayable, trackIdentity } from '$lib/services/tracks';
import { connectivity } from './connectivity.svelte';

type Provider = 'yt-dlp' | 'newpipe';
type ResolvedStream = { url: string; provider: Provider | null };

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
  private onlineAudio: HTMLAudioElement | null = null;
  private ended = false;
  private loadRevision = 0;
  private pendingLoads = 0;
  private commandTail: Promise<void> = Promise.resolve();
  private onTrackEnd: ((filePath: string) => void) | null = null;

  dispose(): void {
    this.loadRevision += 1;
    this.onTrackEnd = null;
    this.releaseOnline();
  }

  setOnTrackEnd(callback: ((filePath: string) => void) | null): void {
    this.onTrackEnd = callback;
  }

  get isFinished(): boolean {
    return this.ended;
  }

  isLoaded(track: Track | null | undefined): boolean {
    return isPlayable(track) && this.loadedPath === trackIdentity(track);
  }

  private reportError(context: string, error: unknown): void {
    this.error = `${context}: ${errorMessage(error)}`;
    console.error(this.error);
  }

  // Serialize playback transitions and reject stale source requests.
  private enqueue<T>(action: () => Promise<T>): Promise<T> {
    const result = this.commandTail.then(action);
    this.commandTail = result.then(
      () => {},
      () => {},
    );
    return result;
  }

  /** Commit only after the chosen audio engine successfully prepares this source. */
  loadTrack(track: Track, startAt = 0): Promise<boolean> {
    if (!isPlayable(track)) {
      this.error = 'Track tidak memiliki sumber audio yang valid.';
      return Promise.resolve(false);
    }

    const request = ++this.loadRevision;
    this.pendingLoads += 1;
    this.isLoading = true;
    return this.enqueue(async () => {
      try {
        if (request !== this.loadRevision) return false;
        return await this.loadOnline(track, request, undefined, Math.max(0, startAt));
      } catch (error) {
        // Preserve the playing source if preparing its replacement fails.
        this.reportError('Gagal memutar audio', error);
        return false;
      } finally {
        this.pendingLoads -= 1;
        this.isLoading = this.pendingLoads > 0;
      }
    });
  }

  private releaseOnline(): void {
    if (!this.onlineAudio) return;
    this.onlineAudio.onended = null;
    this.onlineAudio.ontimeupdate = null;
    this.onlineAudio.onerror = null;
    this.onlineAudio.onpause = null;
    this.onlineAudio.onplaying = null;
    this.onlineAudio.pause();
    this.onlineAudio.removeAttribute('src');
    this.onlineAudio.load();
    this.onlineAudio = null;
  }

  private async loadOnline(
    track: Track,
    request: number,
    excludedProvider?: Provider,
    resumeAt = 0,
    bypassCache = false,
  ): Promise<boolean> {
    let next!: HTMLAudioElement;
    let provider!: Provider | null;
    // Prepare playback before stopping the previous engine, preserving it on errors.
    let excluded = excludedProvider;
    for (let attempt = 0; attempt < 2; attempt++) {
      const resolved = await invoke<ResolvedStream>('resolve_stream', {
        youtubeId: track.youtubeId,
        ...(!connectivity.online ? { offlineOnly: true } : {}),
        ...(excluded ? { excludedProvider: excluded } : {}),
        ...(bypassCache ? { bypassCache: true } : {}),
      });
      if (request !== this.loadRevision) return false;
      provider = resolved.provider;
      next = new Audio(resolved.url);
      next.preload = 'none';
      next.volume = 0;
      let deadline: ReturnType<typeof setTimeout> | undefined;
      try {
        await Promise.race([
          next.play(),
          new Promise<never>((_, reject) => {
            deadline = setTimeout(
              () => reject(new Error('Stream tidak merespons dalam 30 detik')),
              30_000,
            );
          }),
        ]);
        if (resumeAt > 0) next.currentTime = resumeAt;
        break;
      } catch (error) {
        next.pause();
        next.removeAttribute('src');
        next.load();
        if (request !== this.loadRevision) return false;
        if (attempt > 0 || excludedProvider) throw error;
        excluded = provider ?? undefined;
        if (!provider) bypassCache = true;
      } finally {
        clearTimeout(deadline);
      }
    }
    if (request !== this.loadRevision) {
      next.pause();
      next.removeAttribute('src');
      next.load();
      return false;
    }
    this.releaseOnline();
    this.onlineAudio = next;
    next.volume = this.volume / 100;
    this.loadedPath = trackIdentity(track);
    this.currentTime = resumeAt;
    this.ended = false;
    this.isPlaying = true;
    this.error = null;
    next.ontimeupdate = () => {
      if (this.onlineAudio === next) this.currentTime = next.currentTime;
    };
    next.onpause = () => {
      if (this.onlineAudio === next) this.isPlaying = false;
    };
    next.onplaying = () => {
      if (this.onlineAudio === next) this.isPlaying = true;
    };
    next.onended = () => {
      if (this.onlineAudio !== next || this.ended) return;
      this.ended = true;
      this.isPlaying = false;
      this.onTrackEnd?.(trackIdentity(track));
    };
    next.onerror = () => {
      if (this.onlineAudio === next) {
        this.isPlaying = false;
        next.onerror = null;
        if (!excluded) {
          this.pendingLoads++;
          this.isLoading = true;
          void this.enqueue(async () => {
            try {
              if (this.onlineAudio === next && request === this.loadRevision)
                await this.loadOnline(
                  track,
                  request,
                  provider ?? undefined,
                  next.currentTime,
                  !provider,
                );
            } catch (error) {
              if (request === this.loadRevision) {
                this.reportError('Kedua sumber audio gagal', error);
                this.ended = true;
              }
            } finally {
              this.pendingLoads--;
              this.isLoading = this.pendingLoads > 0;
            }
          });
        } else {
          this.error = 'Kedua sumber audio gagal. Tekan Play untuk mencoba ulang.';
          this.ended = true;
        }
      }
    };
    return true;
  }

  /** Returns actual engine playing state. A finished track needs loadTrack(). */
  togglePlay(): Promise<boolean> {
    return this.enqueue(async () => {
      if (!this.loadedPath) return false;
      if (this.ended) return false;

      try {
        if (this.onlineAudio) {
          if (this.onlineAudio.paused) await this.onlineAudio.play();
          else this.onlineAudio.pause();
          this.isPlaying = !this.onlineAudio.paused;
          return this.isPlaying;
        }
        return false;
      } catch (error) {
        this.reportError('Gagal mengubah playback', error);
        return this.isPlaying;
      }
    });
  }

  pause(): Promise<boolean> {
    return this.enqueue(async () => {
      if (!this.isPlaying) return false;
      try {
        if (this.onlineAudio) this.onlineAudio.pause();
        this.isPlaying = false;
      } catch (error) {
        this.reportError('Gagal menjeda audio', error);
      }
      return this.isPlaying;
    });
  }

  stop(): Promise<void> {
    this.loadRevision += 1;
    return this.enqueue(async () => {
      try {
        this.releaseOnline();
        this.loadedPath = null;
        this.isPlaying = false;
        this.ended = false;
        this.currentTime = 0;
      } catch (error) {
        this.reportError('Gagal menghentikan audio', error);
      }
    });
  }

  setVolume(newVolume: number): void {
    if (!Number.isFinite(newVolume)) return;
    this.volume = Math.round(Math.max(0, Math.min(100, newVolume)));
    if (this.onlineAudio) this.onlineAudio.volume = this.volume / 100;
  }

  /** Restore a paused session without resolving a source or starting network playback. */
  restorePosition(seconds: number): void {
    if (!this.loadedPath && Number.isFinite(seconds)) this.currentTime = Math.max(0, seconds);
  }

  /** Guard the path so a queued seek cannot accidentally seek a different song. */
  seek(seconds: number, expectedPath: string | null = this.loadedPath): Promise<boolean> {
    return this.enqueue(async () => {
      if (!this.loadedPath || this.loadedPath !== expectedPath || !Number.isFinite(seconds))
        return false;

      const target = Math.max(0, seconds);
      const previousTime = this.currentTime;
      this.currentTime = target;

      try {
        if (!this.onlineAudio) return false;
        this.onlineAudio.currentTime = target;
        this.ended = false;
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
