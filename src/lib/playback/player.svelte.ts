import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import { isPlayable, trackIdentity } from '$lib/services/tracks';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { clientNetworkFailure, sourceFailure, type SourceFailure } from '$lib/services/source-failure';
import { recordError } from '$lib/services/error-log';
import type { PlaybackSample } from './playback-events';
import { lookupAvailableAudio } from '$lib/services/catalogue-query';
import { defaultPrebuffer, hasFullAudio, prebufferCooldownMs, PreparationTiming, type Prebuffer } from './prebuffer';

type Provider = 'yt-dlp' | 'newpipe';
type ResolvedStream = { url: string; provider: Provider | null; full?: boolean };

function cancellableLoad(automatic = false) {
  const controller = new AbortController();
  const cancelled = new Promise<null>((resolve) =>
    controller.signal.addEventListener('abort', () => resolve(null), { once: true }),
  );
  return { automatic, cancelled, signal: controller.signal, cancel: () => controller.abort() };
}

async function playWithDeadline(audio: HTMLAudioElement, load: ReturnType<typeof cancellableLoad>) {
  if (load.signal.aborted) return false;
  let deadline: ReturnType<typeof setTimeout> | undefined;
  try {
    await Promise.race([
      audio.play(),
      load.cancelled,
      new Promise<never>((_, reject) => {
        deadline = setTimeout(
          () => reject(new Error('The audio stream did not respond within 30 seconds')),
          30_000,
        );
      }),
    ]);
    return !load.signal.aborted;
  } finally {
    clearTimeout(deadline);
  }
}

function terminalFailure(error: unknown): SourceFailure | undefined {
  const failure = sourceFailure(error);
  return ['deleted', 'private', 'restricted'].includes(failure.code) ? failure : undefined;
}

type Preparation = {
  controller: AbortController;
  id: string;
  identity: string;
  expiresAt: number;
  claimed: boolean;
  audio?: HTMLAudioElement;
  terminalError?: SourceFailure;
  result: Promise<ResolvedStream | null>;
};

function unload(audio: HTMLAudioElement) {
  audio.pause();
  audio.removeAttribute('src');
  audio.load();
}

/** Only handles the physical audio engine; no queue/navigation logic. */
export class PlayerStore {
  isPlaying = $state(false);
  isLoading = $state(false);
  isBuffering = $state(false);
  currentTime = $state(0);
  duration = $state(0);
  volume = $state(80);
  private volumeChanged = false;
  error = $state<string | null>(null);
  failure = $state.raw<SourceFailure | null>(null);
  failureTrackIdentity = $state<string | null>(null);

  private loadedPath = $state<string | null>(null);
  private onlineAudio: HTMLAudioElement | null = null;
  private fullUrl?: string;
  private ended = $state(false);
  private watchdog: ReturnType<typeof setInterval> | undefined;
  private wantsPlayback = false;
  get playbackState(): 'loading' | 'buffering' | 'playing' | 'paused' | 'error' | 'idle' {
    if (this.isLoading) return 'loading';
    if (this.isBuffering) return 'buffering';
    if (this.error && !this.isPlaying) return 'error';
    return this.isPlaying ? 'playing' : this.loadedPath ? 'paused' : 'idle';
  }
  private loadRevision = $state<string>(crypto.randomUUID());
  private activeRevision: string | null = null;

  get taskSession(): string {
    return this.loadRevision;
  }
  private cancelLoad: (() => void) | null = null;
  private cancelRecovery: (() => void) | null = null;
  private resume?: ReturnType<typeof cancellableLoad>;
  private commandTail: Promise<void> = Promise.resolve();
  private onTrackEnd: ((filePath: string) => void) | null = null;
  private onTrackFailure: ((filePath: string) => void) | null = null;
  private playedSeconds = 0;
  private listeningPosition: number | null = null;
  private preparation: Preparation | null = null;
  private claimedPreparation: Preparation | null = null;
  private preparationExpiry: ReturnType<typeof setTimeout> | undefined;
  private readonly timing = new PreparationTiming();
  private cooldown: ReturnType<typeof setTimeout> | undefined;
  private complete = false;
  private checkingCache = false;
  private nextCacheCheck = 0;
  canPrebuffer = $state(false);
  // Freeze the window for this track so a new sample cannot cancel its own decoder.
  prebufferLead = $state(20);

  private verifyFullAudio(audio: HTMLAudioElement): void {
    if (this.onlineAudio !== audio || this.complete) return;
    this.complete = true;
    this.cooldown = setTimeout(() => {
      if (this.onlineAudio === audio) this.canPrebuffer = true;
    }, prebufferCooldownMs());
  }

  checkPrebufferSource(youtubeId: string): void {
    const audio = this.onlineAudio;
    if (!audio || this.complete || this.checkingCache || performance.now() < this.nextCacheCheck) return;
    // The proxy can finish writing the file after the decoder stops reading.
    this.checkingCache = true;
    this.nextCacheCheck = performance.now() + 5_000;
    void lookupAvailableAudio([youtubeId]).then((ids) => {
      if (ids.has(youtubeId)) this.verifyFullAudio(audio);
    }).catch(() => {
      // A failed check is never evidence of a complete file.
    }).finally(() => {
      if (this.onlineAudio === audio) this.checkingCache = false;
    });
  }

  prepareNext(track: Track, size: Prebuffer = defaultPrebuffer): void {
    if (!connectivity.online || track.downloaded || !isPlayable(track)) return;
    const identity = trackIdentity(track);
    if (this.preparation?.identity === identity) return;
    this.cancelPreparation();
    const started = performance.now();
    const lifetime = this.prebufferLead * 2000;
    const item: Preparation = {
      id: '',
      controller: new AbortController(),
      identity,
      expiresAt: size.mode === 'full' ? Infinity : started + lifetime,
      claimed: false,
      result: Promise.resolve(null),
    };
    this.preparation = item;
    item.result = connectivity.automatic(
      () => {
        // The backend retires each failed preparation ID, including on transport errors.
        item.id = crypto.randomUUID();
        return invoke<ResolvedStream>('prepare_stream', {
          preparationId: item.id,
          youtubeId: track.youtubeId,
          bufferSize: size,
        });
      },
      () => this.preparation === item && performance.now() < item.expiresAt,
      item.controller.signal,
    )
      .then((resolved) => {
        if (this.preparation !== item && !item.claimed) {
          void this.releasePreparation(item.id);
          return null;
        }
        if (!item.claimed) {
          // Warm the decoder while the previous track is still playing.
          item.audio = new Audio(resolved.url);
          if (resolved.provider && size.mode === 'range') {
            item.audio.oncanplay = () => {
              if (this.preparation === item && performance.now() < item.expiresAt)
                this.timing.record(performance.now() - started);
              if (item.audio) item.audio.oncanplay = null;
            };
          }
          item.audio.preload = 'auto';
          item.audio.load();
        }
        return resolved;
      })
      .catch((error) => {
        item.terminalError = terminalFailure(error);
        return null;
      });
    if (size.mode === 'range') this.preparationExpiry = setTimeout(() => this.cancelPreparation(), lifetime);
  }
  private async releasePreparation(id: string): Promise<void> {
    await invoke('cancel_prepared_stream', { preparationId: id }).catch(() => {});
  }
  private discardPreparation(item: Preparation): void {
    item.controller.abort();
    item.claimed = false;
    if (item.audio) unload(item.audio);
    item.audio = undefined;
    void this.releasePreparation(item.id);
  }
  cancelPreparation(): void {
    clearTimeout(this.preparationExpiry);
    const item = this.preparation;
    this.preparation = null;
    if (item) this.discardPreparation(item);
  }
  private claimPreparation(track: Track): Preparation | null {
    const item = this.preparation;
    if (!item || item.identity !== trackIdentity(track) || performance.now() >= item.expiresAt) {
      this.cancelPreparation();
      return null;
    }
    clearTimeout(this.preparationExpiry);
    item.claimed = true;
    this.claimedPreparation = item;
    this.preparation = null;
    return item;
  }

  private async takePreparedSource(item: Preparation): Promise<ResolvedStream | null> {
    let deadline: ReturnType<typeof setTimeout> | undefined;
    try {
      const resolved = await Promise.race([
        item.result,
        new Promise<null>((resolve) => {
          // Bound only the wait for an unfinished transfer after Next, never the lifetime of a full buffer.
          const wait = Number.isFinite(item.expiresAt) ? Math.max(0, item.expiresAt - performance.now()) : 10_000;
          deadline = setTimeout(() => resolve(null), wait);
        }),
      ]);
      if (item.terminalError) throw item.terminalError;
      if (!resolved || !connectivity.online) {
        this.discardPreparation(item);
        return null;
      }
      await invoke('consume_prepared_stream', { preparationId: item.id });
      return resolved;
    } catch (error) {
      this.discardPreparation(item);
      if (terminalFailure(error)) throw error;
      return null;
    } finally {
      clearTimeout(deadline);
    }
  }

  private cancelSession(): void {
    this.cancelPendingLoad();
    this.cancelPreparation();
    if (this.claimedPreparation) this.discardPreparation(this.claimedPreparation);
    this.loadRevision = crypto.randomUUID();
    this.wantsPlayback = false;
    this.error = null;
    this.failure = null;
    this.failureTrackIdentity = null;
  }

  private resetAudio(): void {
    this.releaseOnline();
    this.loadedPath = null;
    this.isPlaying = false;
    this.ended = false;
    this.currentTime = 0;
    this.duration = 0;
  }

  dispose(): void {
    this.cancelSession();
    this.onTrackEnd = null;
    this.onTrackFailure = null;
    this.resetAudio();
  }

  setOnTrackEnd(callback: ((filePath: string) => void) | null): void {
    this.onTrackEnd = callback;
  }

  setOnTrackFailure(callback: ((filePath: string) => void) | null): void {
    this.onTrackFailure = callback;
  }

  private samplePosition(): void {
    const audio = this.onlineAudio;
    if (!audio || audio.seeking || this.listeningPosition === null) return;
    const delta = audio.currentTime - this.listeningPosition;
    this.playedSeconds += Math.max(0, delta);
    this.listeningPosition = audio.currentTime;
  }

  playbackSample(): PlaybackSample {
    this.samplePosition();
    return { position: this.onlineAudio?.currentTime ?? this.currentTime,
      duration: this.onlineAudio?.duration, playedMs: Math.round(this.playedSeconds * 1000) };
  }

  private pauseSampling(): void {
    this.samplePosition();
    this.listeningPosition = null;
  }

  private resumeSampling(audio: HTMLAudioElement): void {
    if (this.onlineAudio === audio && !audio.paused && !audio.seeking && this.listeningPosition === null)
      this.listeningPosition = audio.currentTime;
  }

  get isFinished(): boolean {
    return this.ended;
  }

  isLoaded(track: Track | null | undefined): boolean {
    return isPlayable(track) && this.loadedPath === trackIdentity(track);
  }

  private reportError(context: string, error: unknown, detail = error): void {
    this.failure = sourceFailure(error);
    this.error = `${context}: ${this.failure.message}`;
    recordError('Playback', detail, [context, this.failureTrackIdentity, this.failure.code].filter(Boolean).join(' · '));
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

  cancelPendingResume(): boolean {
    if (!this.resume) return false;
    this.resume.cancel();
    this.resume = undefined;
    return true;
  }

  cancelPendingLoad(): void {
    this.cancelPendingResume();
    this.cancelRecovery?.();
    if (!this.cancelLoad) return;
    this.loadRevision = this.activeRevision ?? crypto.randomUUID();
    this.cancelLoad();
    this.cancelLoad = null;
    this.isLoading = false;
  }

  /** Commit only after the chosen audio engine successfully prepares this source. */
  loadTrack(track: Track, startAt = 0, beforeSwitch?: (sample: PlaybackSample) => void, automatic = false): Promise<boolean> {
    if (!isPlayable(track)) {
      this.error = 'This track has no playable audio source.';
      return Promise.resolve(false);
    }

    this.cancelPendingLoad();
    const request = (this.loadRevision = crypto.randomUUID());
    const load = cancellableLoad(automatic);
    const { cancel, cancelled } = load;
    this.cancelLoad = cancel;
    this.failureTrackIdentity = trackIdentity(track);
    if (!connectivity.online || track.downloaded) this.cancelPreparation();
    const prepared = this.claimPreparation(track);
    this.wantsPlayback = true;
    this.error = null;
    this.failure = null;
    this.isLoading = true;
    return this.enqueue(async () => {
      let resolved: ResolvedStream | null = null;
      try {
        resolved = prepared
          ? await Promise.race([this.takePreparedSource(prepared), cancelled])
          : null;
        if (request !== this.loadRevision) {
          if (prepared) this.discardPreparation(prepared);
          return false;
        }
        if (prepared && !connectivity.online) this.discardPreparation(prepared);
        const audio = prepared?.audio;
        if (prepared) prepared.audio = undefined;
        return await this.loadOnline(
          track,
          request,
          load,
          undefined,
          Math.max(0, startAt),
          false,
          false,
          connectivity.online ? resolved : null,
          beforeSwitch,
          audio,
        );
      } catch (error) {
        if (request === this.loadRevision) {
          // The previous element still owns its end and recovery handlers after a failed switch.
          if (this.activeRevision) {
            this.loadRevision = this.activeRevision;
            this.wantsPlayback = this.wantsPlayback && this.isPlaying;
          }
          this.reportError('Could not play audio', error);
        }
        return false;
      } finally {
        if (resolved?.full && resolved.url !== this.fullUrl) this.releaseFullStream(resolved.url);
        if (this.claimedPreparation === prepared) this.claimedPreparation = null;
        if (this.cancelLoad === cancel) {
          this.cancelLoad = null;
          this.isLoading = false;
        }
      }
    });
  }

  private releaseFullStream(url: string): void {
    void invoke('release_full_stream', { url }).catch(() => {});
  }

  private releaseOnline(): void {
    clearTimeout(this.cooldown);
    this.complete = false;
    this.checkingCache = false;
    this.nextCacheCheck = 0;
    this.canPrebuffer = false;
    this.pauseSampling();
    this.activeRevision = null;
    clearInterval(this.watchdog);
    this.watchdog = undefined;
    this.isBuffering = false;
    if (!this.onlineAudio) return;
    this.onlineAudio.onended = null;
    this.onlineAudio.onprogress = null;
    this.onlineAudio.ontimeupdate = null;
    this.onlineAudio.onerror = null;
    this.onlineAudio.onpause = null;
    this.onlineAudio.onplaying = null;
    this.onlineAudio.onwaiting = null;
    this.onlineAudio.onstalled = null;
    this.onlineAudio.onseeking = null;
    this.onlineAudio.onseeked = null;
    this.onlineAudio.ondurationchange = null;
    unload(this.onlineAudio);
    this.onlineAudio = null;
    if (this.fullUrl) this.releaseFullStream(this.fullUrl);
    this.fullUrl = undefined;
  }

  private async loadOnline(
    track: Track,
    request: string,
    load: ReturnType<typeof cancellableLoad>,
    excludedProvider?: Provider,
    resumeAt = 0,
    bypassCache = false,
    recoveryAttempted = false,
    prepared: ResolvedStream | null = null,
    beforeSwitch?: (sample: PlaybackSample) => void,
    preloaded?: HTMLAudioElement,
  ): Promise<boolean> {
    let next!: HTMLAudioElement;
    let provider!: Provider | null;
    let usedPreparation = false;
    // Prepare playback before stopping the previous engine, preserving it on errors.
    let excluded = excludedProvider;
    // A speculative URL can expire or be released. Re-resolve with local audio
    // still eligible before falling back to another provider or bypassing cache.
    for (let attempt = prepared ? -1 : 0; attempt < 2; attempt++) {
      let resolved = prepared;
      if (attempt >= 0) {
        const source = this.resolveStream({
          youtubeId: track.youtubeId,
          ...(load.automatic ? { automatic: true } : {}),
          ...(!connectivity.online ? { offlineOnly: true } : {}),
          ...(excluded ? { excludedProvider: excluded } : {}),
          ...(bypassCache ? { bypassCache: true } : {}),
        }, load.signal);
        resolved = await Promise.race([source, load.cancelled]);
      }
      if (!resolved || load.signal.aborted || request !== this.loadRevision) return false;
      provider = resolved.provider;
      usedPreparation = resolved === prepared;
      next = usedPreparation && preloaded ? preloaded : new Audio(resolved.url);
      if (next !== preloaded) next.preload = 'none';
      // Chromium can abort even audio-only playback started at zero volume in the background.
      next.volume = this.volume / 100;
      try {
        if (resumeAt > 0) next.currentTime = resumeAt;
        if (!(await playWithDeadline(next, load)) || load.signal.aborted) {
          unload(next);
          return false;
        }
        break;
      } catch (error) {
        unload(next);
        if (load.signal.aborted || request !== this.loadRevision) return false;
        if (
          error instanceof DOMException &&
          error.name === 'AbortError' &&
          error.message.includes('paused to save power')
        ) {
          throw error;
        }
        if (terminalFailure(error)) throw error;
        if (load.automatic && provider && (!connectivity.online || clientNetworkFailure(error))) {
          await connectivity.waitUntilOnline(load.signal);
          attempt--;
          continue;
        }
        if (attempt === -1) {
          excluded = provider ?? undefined;
          continue;
        }
        if (attempt > 0 || (excluded && provider)) throw error;
        excluded = provider ?? undefined;
        if (!provider && connectivity.online) bypassCache = true;
      }
    }
    if (request !== this.loadRevision) {
      unload(next);
      return false;
    }
    beforeSwitch?.(this.playbackSample());
    this.releaseOnline();
    if (!recoveryAttempted) this.playedSeconds = 0;
    this.onlineAudio = next;
    if (usedPreparation && prepared?.full) this.fullUrl = prepared.url;
    this.prebufferLead = this.timing.leadSeconds;
    const checkBuffer = () => {
      if (!this.complete && hasFullAudio(next)) this.verifyFullAudio(next);
    };
    next.onprogress = checkBuffer;
    if (provider && !this.fullUrl) checkBuffer();
    else this.verifyFullAudio(next);
    this.activeRevision = request;
    next.volume = this.volume / 100;
    this.loadedPath = trackIdentity(track);
    this.currentTime = next.currentTime;
    this.ended = false;
    this.isPlaying = this.wantsPlayback && !next.paused;
    if (provider && this.isPlaying && !load.signal.aborted) {
      void invoke('confirm_stream_provider', { provider, prepared: usedPreparation }).catch(() => {});
    }
    if (!this.wantsPlayback) next.pause();
    this.resumeSampling(next);
    this.error = null;
    this.failure = null;
    let lastProgress = Date.now();
    let lastPosition = next.currentTime;
    let recovering = false;
    const updateDuration = () => {
      if (this.onlineAudio === next)
        this.duration = Number.isFinite(next.duration) && next.duration > 0 ? next.duration : 0;
    };
    next.ondurationchange = updateDuration;
    updateDuration();
    const progress = () => {
      checkBuffer();
      if (next.currentTime !== lastPosition) {
        lastPosition = next.currentTime;
        lastProgress = Date.now();
        this.isBuffering = false;
        this.resumeSampling(next);
      }
    };
    next.ontimeupdate = () => {
      this.samplePosition();
      progress();
      if (this.onlineAudio === next) this.currentTime = next.currentTime;
    };
    const end = () => {
      if (this.onlineAudio !== next || this.ended) return;
      this.cancelRecovery?.();
      this.pauseSampling();
      this.currentTime = next.currentTime;
      this.ended = true;
      this.isPlaying = false;
      this.isBuffering = false;
      if (request === this.loadRevision) {
        this.wantsPlayback = false;
        this.onTrackEnd?.(trackIdentity(track));
      } else {
        void this.enqueue(async () => {
          if (request === this.loadRevision && this.ended) this.onTrackEnd?.(trackIdentity(track));
        });
      }
    };
    const hasEnded = () => next.ended || (
      this.wantsPlayback && next.paused && !next.seeking && Number.isFinite(next.duration) &&
      next.duration > 0 && next.currentTime >= next.duration
    );
    next.onended = end;
    next.onpause = () => {
      if (this.onlineAudio !== next || !next.paused) return;
      // Some media engines deliver pause before ended, or omit the latter.
      if (hasEnded()) {
        end();
        return;
      }
      this.pauseSampling();
      this.isPlaying = false;
      if (request === this.loadRevision) this.wantsPlayback = false;
      this.isBuffering = false;
    };
    next.onplaying = () => {
      if (this.onlineAudio !== next || next.paused || this.ended) return;
      this.resumeSampling(next);
      this.isPlaying = true;
      if (request === this.loadRevision) this.wantsPlayback = true;
      this.isBuffering = false;
      lastProgress = Date.now();
    };
    const recover = (reason: unknown) => {
      if (this.onlineAudio !== next || recovering || this.ended || !this.wantsPlayback ||
        request !== this.loadRevision) return;
      this.failureTrackIdentity = trackIdentity(track);
      recovering = true;
      this.pauseSampling();
      this.isBuffering = this.wantsPlayback;
      this.currentTime = next.currentTime;
      const automatic = load.automatic && !next.seeking;
      const interrupted = automatic && provider && (!connectivity.online || clientNetworkFailure(reason));
      if (!interrupted && (excluded || recoveryAttempted || !connectivity.online)) {
        this.wantsPlayback = false;
        next.pause();
        this.isPlaying = false;
        this.isBuffering = false;
        this.reportError(
          'Both audio sources failed',
          'The audio connection was interrupted. Retry or skip the track.',
          reason,
        );
        this.ended = true;
        this.onTrackFailure?.(trackIdentity(track));
        return;
      }
      const recovery = cancellableLoad(automatic);
      this.cancelRecovery = () => {
        recovery.cancel();
        this.cancelRecovery = null;
        recovering = false;
        this.isBuffering = false;
      };
      void this.enqueue(async () => {
        try {
          if (interrupted) {
            await connectivity.waitUntilOnline(recovery.signal);
          }
          if (!recovery.signal.aborted && this.onlineAudio === next && request === this.loadRevision)
            await this.loadOnline(
              track,
              request,
              recovery,
              interrupted ? undefined : provider ?? undefined,
              next.currentTime,
              !provider,
              true,
            );
        } catch (error) {
          if (!recovery.signal.aborted && request === this.loadRevision) {
            this.wantsPlayback = false;
            next.pause();
            const origin = usedPreparation ? 'Prebuffer' : 'Playback';
            this.reportError(
              'Both audio sources failed',
              error,
              `${origin} (${provider ?? 'local'}) at ${this.currentTime.toFixed(2)}s: ${String(reason)}. Recovery: ${String(error)}`,
            );
            this.isPlaying = false;
            this.ended = true;
            this.onTrackFailure?.(trackIdentity(track));
          }
        } finally {
          if (!recovery.signal.aborted) {
            this.cancelRecovery = null;
            recovering = false;
            if (this.onlineAudio === next) this.isBuffering = false;
          }
        }
      });
    };
    next.onerror = () => recover(next.error?.message || `Media error ${next.error?.code ?? 'unknown'}`);
    const waiting = () => {
      if (this.onlineAudio === next && this.wantsPlayback && !this.ended) {
        this.pauseSampling();
        this.isBuffering = true;
      }
    };
    next.onseeking = () => { if (this.onlineAudio === next) this.listeningPosition = null; };
    next.onseeked = () => this.resumeSampling(next);
    next.onwaiting = waiting;
    next.onstalled = waiting;
    this.watchdog = setInterval(() => {
      if (this.onlineAudio !== next || this.ended) return;
      if (hasEnded()) {
        end();
        return;
      }
      if (!this.wantsPlayback) {
        lastProgress = Date.now();
        return;
      }
      progress();
      if (Date.now() - lastProgress >= 4_000) waiting();
      if (Date.now() - lastProgress >= 15_000) recover('The audio connection did not advance for 15 seconds.');
    }, 1000);
    return true;
  }

  private async resolveStream(
    args: Record<string, unknown>,
    signal: AbortSignal,
  ): Promise<ResolvedStream> {
    let attempt = 0;
    while (true) {
      try {
        const stream = await invoke<ResolvedStream>('resolve_stream', args);
        if (!signal.aborted && stream.provider) connectivity.succeeded();
        return stream;
      } catch (error) {
        if (signal.aborted) throw error;
        if (!args.offlineOnly) connectivity.failed(error);
        if (args.automatic && !args.offlineOnly && clientNetworkFailure(error)) {
          await connectivity.waitUntilOnline(signal);
          continue;
        }
        // A rate-limited provider cannot recover by immediately repeating the same request.
        if (/\b429\b|too many requests/i.test(String(error))) throw error;
        if (attempt >= 1 || !connectivity.online || !sourceFailure(error).retryable) throw error;
        attempt++;
        await new Promise((resolve) => setTimeout(resolve, 500));
        if (signal.aborted || !this.wantsPlayback)
          throw new Error('Playback cancelled');
      }
    }
  }

  togglePlay(): Promise<boolean> {
    if (this.cancelPendingResume()) return Promise.resolve(false);
    if ((this.isBuffering || this.cancelRecovery) && this.onlineAudio && this.wantsPlayback) {
      this.cancelRecovery?.();
      this.wantsPlayback = false;
      this.pauseSampling();
      this.onlineAudio.pause();
      this.isPlaying = false;
      this.isBuffering = false;
      return Promise.resolve(false);
    }
    // Register before enqueueing so an immediate Stop or track change can interrupt play().
    const resume = cancellableLoad();
    if (this.onlineAudio?.paused) this.resume = resume;
    return this.enqueue(async () => {
      const audio = this.onlineAudio;
      try {
        if (!this.loadedPath || this.ended || !audio || resume.signal.aborted) return false;
        if (audio.paused) {
          this.resume = resume;
          this.isBuffering = true;
          if (!(await playWithDeadline(audio, resume)) || resume.signal.aborted) {
            audio.pause();
            this.isPlaying = false;
            return false;
          }
          this.resumeSampling(audio);
          this.error = null;
          this.failure = null;
        } else {
          this.pauseSampling();
          audio.pause();
        }
        this.isPlaying = !audio.paused;
        this.wantsPlayback = this.isPlaying;
        return this.isPlaying;
      } catch (error) {
        audio?.pause();
        this.isPlaying = false;
        if (resume.signal.aborted) return false;
        this.wantsPlayback = false;
        this.reportError('Could not change playback', error);
        return false;
      } finally {
        this.isBuffering = false;
        if (this.resume === resume) this.resume = undefined;
      }
    });
  }

  pause(): Promise<boolean> {
    this.cancelPendingResume();
    this.cancelPreparation();
    this.cancelRecovery?.();
    this.wantsPlayback = false;
    this.isBuffering = false;
    return this.enqueue(async () => {
      if (!this.isPlaying) return false;
      try {
        this.pauseSampling();
        if (this.onlineAudio) this.onlineAudio.pause();
        this.isPlaying = false;
      } catch (error) {
        this.reportError('Could not pause audio', error);
      }
      return this.isPlaying;
    });
  }

  stop(): Promise<void> {
    this.cancelSession();
    return this.enqueue(async () => {
      try {
        this.resetAudio();
      } catch (error) {
        this.reportError('Could not stop audio', error);
      }
    });
  }

  setVolume(newVolume: number): void {
    if (!Number.isFinite(newVolume)) return;
    this.volumeChanged = true;
    this.applyVolume(newVolume);
  }

  restoreVolume(volume: number): void {
    if (!this.volumeChanged && Number.isFinite(volume)) this.applyVolume(volume);
  }

  private applyVolume(newVolume: number): void {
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
        this.pauseSampling();
        this.onlineAudio.currentTime = target;
        this.currentTime = this.onlineAudio.currentTime;
        this.resumeSampling(this.onlineAudio);
        this.ended = false;
        this.error = null;
        this.failure = null;
        return true;
      } catch (error) {
        this.currentTime = previousTime;
        this.reportError('Could not seek in the audio', error);
        return false;
      }
    });
  }
}

// A lazy route can import a timestamped copy of this module while the shell is mounted.
export const player: PlayerStore = import.meta.hot?.data.player ?? new PlayerStore();

if (import.meta.hot) {
  import.meta.hot.data.player = player;
  // Load updated playback code only after all its consumers can start together.
  import.meta.hot.accept((updated) => {
    if (updated) window.location.reload();
  });
}
