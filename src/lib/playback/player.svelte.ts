import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import { isPlayable, trackIdentity } from '$lib/services/tracks';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { sourceFailure, type SourceFailure } from '$lib/services/source-failure';

type Provider = 'yt-dlp' | 'newpipe';
type ResolvedStream = { url: string; provider: Provider | null };
type Preparation = {
  id: string;
  identity: string;
  claimed: boolean;
  result: Promise<ResolvedStream | null>;
};

function errorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** Only handles the physical audio engine; no queue/navigation logic. */
export class PlayerStore {
  isPlaying = $state(false);
  isLoading = $state(false);
  isBuffering = $state(false);
  currentTime = $state(0);
  volume = $state(80);
  error = $state<string | null>(null);
  failure = $state.raw<SourceFailure | null>(null);
  failureTrackIdentity = $state<string | null>(null);

  private loadedPath: string | null = null;
  private onlineAudio: HTMLAudioElement | null = null;
  private ended = false;
  private watchdog: ReturnType<typeof setInterval> | undefined;
  private wantsPlayback = false;
  get playbackState(): 'loading' | 'buffering' | 'playing' | 'paused' | 'error' | 'idle' {
    if (this.isLoading) return 'loading';
    if (this.isBuffering) return 'buffering';
    if (this.error && !this.isPlaying) return 'error';
    return this.isPlaying ? 'playing' : this.loadedPath ? 'paused' : 'idle';
  }
  private loadRevision = 0;
  private pendingLoads = 0;
  private commandTail: Promise<void> = Promise.resolve();
  private onTrackEnd: ((filePath: string) => void) | null = null;
  private preparation: Preparation | null = null;
  private claimedPreparation: Preparation | null = null;
  private preparationExpiry: ReturnType<typeof setTimeout> | undefined;

  prepareNext(track: Track): void {
    if (!connectivity.online || track.source !== 'youtube' || !isPlayable(track)) return;
    const identity = trackIdentity(track);
    if (this.preparation?.identity === identity) return;
    this.cancelPreparation();
    const item: Preparation = {
      id: crypto.randomUUID(),
      identity,
      claimed: false,
      result: Promise.resolve(null),
    };
    this.preparation = item;
    item.result = invoke<ResolvedStream>('prepare_stream', {
      preparationId: item.id,
      youtubeId: track.youtubeId,
    })
      .then((resolved) => {
        if (this.preparation !== item && !item.claimed) {
          void this.releasePreparation(item.id);
          return null;
        }
        return resolved;
      })
      .catch(() => null);
    this.preparationExpiry = setTimeout(() => this.cancelPreparation(), 60_000);
  }
  private async releasePreparation(id: string): Promise<void> {
    await invoke('cancel_prepared_stream', { preparationId: id }).catch(() => {});
  }
  cancelPreparation(): void {
    clearTimeout(this.preparationExpiry);
    const item = this.preparation;
    this.preparation = null;
    if (item) void this.releasePreparation(item.id);
  }
  private claimPreparation(track: Track): Preparation | null {
    const item = this.preparation;
    if (!item || item.identity !== trackIdentity(track)) {
      this.cancelPreparation();
      return null;
    }
    clearTimeout(this.preparationExpiry);
    item.claimed = true;
    this.claimedPreparation = item;
    this.preparation = null;
    return item;
  }

  dispose(): void {
    this.cancelPreparation();
    if (this.claimedPreparation) void this.releasePreparation(this.claimedPreparation.id);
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
    this.failure = sourceFailure(error);
    this.error = `${context}: ${this.failure.message}`;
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
      this.error = 'This track has no playable audio source.';
      return Promise.resolve(false);
    }

    const request = ++this.loadRevision;
    this.failureTrackIdentity = trackIdentity(track);
    const prepared = this.claimPreparation(track);
    this.wantsPlayback = true;
    this.error = null;
    this.failure = null;
    this.pendingLoads += 1;
    this.isLoading = true;
    return this.enqueue(async () => {
      try {
        const resolved = prepared ? await prepared.result : null;
        if (request !== this.loadRevision) {
          if (prepared) void this.releasePreparation(prepared.id);
          return false;
        }
        if (prepared)
          void invoke('consume_prepared_stream', { preparationId: prepared.id }).catch(() => {});
        return await this.loadOnline(
          track,
          request,
          undefined,
          Math.max(0, startAt),
          false,
          false,
          resolved,
        );
      } catch (error) {
        // Preserve the playing source if preparing its replacement fails.
        this.reportError('Could not play audio', error);
        return false;
      } finally {
        if (this.claimedPreparation === prepared) this.claimedPreparation = null;
        this.pendingLoads -= 1;
        this.isLoading = this.pendingLoads > 0;
      }
    });
  }

  private releaseOnline(): void {
    clearInterval(this.watchdog);
    this.watchdog = undefined;
    this.isBuffering = false;
    if (!this.onlineAudio) return;
    this.onlineAudio.onended = null;
    this.onlineAudio.ontimeupdate = null;
    this.onlineAudio.onerror = null;
    this.onlineAudio.onpause = null;
    this.onlineAudio.onplaying = null;
    this.onlineAudio.onwaiting = null;
    this.onlineAudio.onstalled = null;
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
    recoveryAttempted = false,
    prepared: ResolvedStream | null = null,
  ): Promise<boolean> {
    let next!: HTMLAudioElement;
    let provider!: Provider | null;
    const bilibili = track.source === 'bilibili';
    const recoveryError = bilibili ? 'Bilibili audio failed' : 'Both audio sources failed';
    // Prepare playback before stopping the previous engine, preserving it on errors.
    let excluded = excludedProvider;
    for (let attempt = 0; attempt < 2; attempt++) {
      const resolved =
        attempt === 0 && prepared
          ? prepared
          : await this.resolveStream(track, {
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
              () => reject(new Error('The audio stream did not respond within 30 seconds')),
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
        if (attempt > 0 || excludedProvider || (bilibili && recoveryAttempted)) throw error;
        if (!bilibili) excluded = provider ?? undefined;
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
    this.isPlaying = this.wantsPlayback;
    if (!this.wantsPlayback) next.pause();
    this.error = null;
    this.failure = null;
    let lastProgress = Date.now();
    let lastPosition = next.currentTime;
    let recovering = false;
    const progress = () => {
      if (next.currentTime !== lastPosition) {
        lastPosition = next.currentTime;
        lastProgress = Date.now();
        this.isBuffering = false;
      }
    };
    next.ontimeupdate = () => {
      progress();
      if (this.onlineAudio === next) this.currentTime = next.currentTime;
    };
    next.onpause = () => {
      if (this.onlineAudio === next) {
        this.isPlaying = false;
        if (request === this.loadRevision) this.wantsPlayback = false;
        this.isBuffering = false;
      }
    };
    next.onplaying = () => {
      if (this.onlineAudio === next) {
        this.isPlaying = true;
        this.wantsPlayback = true;
        this.isBuffering = false;
        lastProgress = Date.now();
      }
    };
    next.onended = () => {
      if (this.onlineAudio !== next || this.ended) return;
      if (request !== this.loadRevision) {
        this.isPlaying = false;
        return;
      }
      this.ended = true;
      this.isPlaying = false;
      this.isBuffering = false;
      this.wantsPlayback = false;
      this.onTrackEnd?.(trackIdentity(track));
    };
    const recover = () => {
      if (this.onlineAudio !== next || recovering || request !== this.loadRevision) return;
      recovering = true;
      next.onerror = null;
      this.isBuffering = this.wantsPlayback;
      this.currentTime = next.currentTime;
      if (excluded || recoveryAttempted || !connectivity.online) {
        this.wantsPlayback = false;
        next.pause();
        this.isPlaying = false;
        this.isBuffering = false;
        this.reportError(
          recoveryError,
          'The audio connection was interrupted. Retry or skip the track.',
        );
        this.ended = true;
        return;
      }
      void this.enqueue(async () => {
        try {
          if (this.onlineAudio === next && request === this.loadRevision && this.wantsPlayback)
            await this.loadOnline(
              track,
              request,
              bilibili ? undefined : (provider ?? undefined),
              next.currentTime,
              !provider,
              true,
            );
        } catch (error) {
          if (request === this.loadRevision) {
            this.wantsPlayback = false;
            next.pause();
            this.reportError(recoveryError, error);
            this.isPlaying = false;
            this.ended = true;
          }
        } finally {
          if (request === this.loadRevision) this.isBuffering = false;
          // Pausing during recovery must not resume the replacement source.
          if (!this.wantsPlayback && this.onlineAudio) {
            this.onlineAudio.pause();
            this.isPlaying = false;
          }
        }
      });
    };
    next.onerror = recover;
    const waiting = () => {
      if (this.onlineAudio === next && this.wantsPlayback && !this.ended) this.isBuffering = true;
    };
    next.onwaiting = waiting;
    next.onstalled = waiting;
    this.watchdog = setInterval(() => {
      if (this.onlineAudio !== next || this.ended || !this.wantsPlayback) {
        lastProgress = Date.now();
        return;
      }
      progress();
      if (Date.now() - lastProgress >= 4_000) waiting();
      if (Date.now() - lastProgress >= 15_000) recover();
    }, 1000);
    return true;
  }

  /** Returns actual engine playing state. A finished track needs loadTrack(). */
  private async resolveStream(
    track: Track,
    args: Record<string, unknown>,
  ): Promise<ResolvedStream> {
    if (track.source === 'bilibili') {
      if (!connectivity.online) throw new Error('Connect to the internet to play Bilibili audio.');
      return invoke<ResolvedStream>('resolve_bilibili_stream', {
        videoId: track.id.slice('bilibili:'.length),
      });
    }
    for (let attempt = 0; ; attempt++) {
      try {
        const stream = await invoke<ResolvedStream>('resolve_stream', args);
        if (stream.provider) connectivity.succeeded();
        return stream;
      } catch (error) {
        if (!args.offlineOnly) connectivity.failed(error);
        if (attempt >= 1 || !connectivity.online || !sourceFailure(error).retryable) throw error;
        const revision = this.loadRevision;
        await new Promise((resolve) => setTimeout(resolve, 500));
        if (revision !== this.loadRevision || !this.wantsPlayback)
          throw new Error('Playback cancelled');
      }
    }
  }

  togglePlay(): Promise<boolean> {
    if (this.isBuffering && this.onlineAudio && this.wantsPlayback) {
      this.wantsPlayback = false;
      this.onlineAudio.pause();
      this.isPlaying = false;
      this.isBuffering = false;
      return Promise.resolve(false);
    }
    return this.enqueue(async () => {
      if (!this.loadedPath) return false;
      if (this.ended) return false;

      try {
        if (this.onlineAudio) {
          if (this.onlineAudio.paused) await this.onlineAudio.play();
          else this.onlineAudio.pause();
          this.isPlaying = !this.onlineAudio.paused;
          this.wantsPlayback = this.isPlaying;
          this.isBuffering = false;
          return this.isPlaying;
        }
        return false;
      } catch (error) {
        this.reportError('Could not change playback', error);
        return this.isPlaying;
      }
    });
  }

  pause(): Promise<boolean> {
    this.cancelPreparation();
    this.wantsPlayback = false;
    this.isBuffering = false;
    return this.enqueue(async () => {
      if (!this.isPlaying) return false;
      try {
        if (this.onlineAudio) this.onlineAudio.pause();
        this.isPlaying = false;
      } catch (error) {
        this.reportError('Could not pause audio', error);
      }
      return this.isPlaying;
    });
  }

  stop(): Promise<void> {
    this.cancelPreparation();
    if (this.claimedPreparation) void this.releasePreparation(this.claimedPreparation.id);
    this.loadRevision += 1;
    this.wantsPlayback = false;
    return this.enqueue(async () => {
      try {
        this.releaseOnline();
        this.loadedPath = null;
        this.isPlaying = false;
        this.ended = false;
        this.currentTime = 0;
      } catch (error) {
        this.reportError('Could not stop audio', error);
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
        this.reportError('Could not seek in the audio', error);
        return false;
      }
    });
  }
}

export const player = new PlayerStore();

if (import.meta.hot) {
  import.meta.hot.dispose(() => player.dispose());
}
