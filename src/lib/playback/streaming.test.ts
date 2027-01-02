import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { reservationSeconds } from './prebuffer';
import { PlayerStore, player } from './player.svelte';
import { connectivity } from '$lib/stores/connectivity.svelte';
import * as errorLog from '$lib/services/error-log';

class AudioFixture {
  buffered?: TimeRanges;
  onprogress?: () => void;
  oncanplay?: () => void;
  static instances: AudioFixture[] = [];
  currentTime = 0;
  duration = 60;
  volume = 1;
  paused = true;
  preload = '';
  onended: (() => void) | null = null;
  ontimeupdate: (() => void) | null = null;
  ondurationchange: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onpause: (() => void) | null = null;
  onplaying: (() => void) | null = null;
  onwaiting: (() => void) | null = null;
  onstalled: (() => void) | null = null;
  constructor(public src: string) {
    AudioFixture.instances.push(this);
  }
  async play() {
    this.paused = false;
  }
  pause() {
    this.paused = true;
  }
  load() {}
  removeAttribute() {
    this.src = '';
  }
}
const track = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube' as const,
  title: 'Song',
  duration: 60,
};
beforeEach(() => {
  connectivity.online = true;
  vi.stubGlobal('Audio', AudioFixture);
  AudioFixture.instances = [];
  vi.mocked(invoke).mockReset();
});
it('retries a transient resolver failure once and never automatically retries private videos', async () => {
  vi.useFakeTimers();
  const store = new PlayerStore();
  vi.mocked(invoke).mockRejectedValue(new Error('Connection timed out'));
  const pending = store.loadTrack(track);
  await vi.advanceTimersByTimeAsync(501);
  expect(await pending).toBe(false);
  expect(invoke).toHaveBeenCalledTimes(2);
  expect(store.failure?.code).toBe('network');
  vi.mocked(invoke).mockReset().mockRejectedValue('Private video');
  expect(await store.loadTrack(track)).toBe(false);
  expect(invoke).toHaveBeenCalledTimes(1);
  expect(store.failure?.code).toBe('private');
  store.dispose();
});
afterEach(() => {
  connectivity.online = true;
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  player.dispose();
});

it('reserves the prebuffer and handoff windows, including the overlap', () => {
  expect(reservationSeconds('range', 51, 20, true)).toBe(0);
  expect(reservationSeconds('range', 50, 20, true)).toBe(30);
  expect(reservationSeconds('range', 31, 20, true)).toBe(30);
  expect(reservationSeconds('range', 30, 20, true)).toBe(30);
  expect(reservationSeconds('range', 0, 20, true)).toBe(0);
  expect(reservationSeconds('full', 300, 20, false)).toBe(30);
  expect(reservationSeconds('full', 300, 20, true)).toBe(0);
});

it('reports completion once when a terminal pause arrives before the ended event', async () => {
  const store = new PlayerStore();
  const ended = vi.fn();
  store.setOnTrackEnd(ended);
  vi.mocked(invoke).mockResolvedValue({ url: 'http://127.0.0.1/audio', provider: null });
  await store.loadTrack(track);
  const audio = AudioFixture.instances[0];
  audio.duration = 18.75;
  audio.ondurationchange?.();
  audio.currentTime = audio.duration;
  audio.paused = true;
  audio.onpause?.();
  expect(store.duration).toBe(18.75);
  expect(store.currentTime).toBe(18.75);
  expect(store.isFinished).toBe(true);
  audio.onended?.();
  expect(ended).toHaveBeenCalledExactlyOnceWith(track.id);
  store.dispose();
});

it('does not interpret an explicit pause at the final position as completion', async () => {
  const store = new PlayerStore();
  const ended = vi.fn();
  store.setOnTrackEnd(ended);
  vi.mocked(invoke).mockResolvedValue({ url: 'http://127.0.0.1/audio', provider: null });
  await store.loadTrack(track);
  const audio = AudioFixture.instances[0];
  audio.currentTime = audio.duration;
  await store.pause();
  audio.onpause?.();
  expect(ended).not.toHaveBeenCalled();
  expect(store.isFinished).toBe(false);
  store.dispose();
});

it.each(['offline', 'downloaded'])('prefers saved audio to a speculative stream when %s', async (condition) => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'prepare_stream') return { url: 'http://127.0.0.1/remote', provider: 'yt-dlp' };
    if (command === 'resolve_stream') return { url: 'http://127.0.0.1/saved', provider: null };
  });
  store.prepareNext(track);
  connectivity.online = condition !== 'offline';
  expect(await store.loadTrack({ ...track, downloaded: condition === 'downloaded' })).toBe(true);
  expect(AudioFixture.instances[0].src).toBe('http://127.0.0.1/saved');
  expect(invoke).not.toHaveBeenCalledWith('consume_prepared_stream', expect.anything());
  store.dispose();
});
it.each(['pause', 'stop'] as const)('allows %s during a stalled resume', async (command) => {
  vi.useFakeTimers();
  const store = new PlayerStore();
  vi.mocked(invoke).mockResolvedValue({ url: 'http://127.0.0.1/audio' });
  await store.loadTrack(track);
  await store.pause();
  const audio = AudioFixture.instances[0];
  const pending = Promise.withResolvers<void>();
  vi.spyOn(audio, 'play').mockReturnValueOnce(pending.promise);
  const resume = store.togglePlay();
  await vi.advanceTimersByTimeAsync(0);
  expect(store.isBuffering).toBe(true);
  await store[command]();
  expect(await resume).toBe(false);
  pending.resolve();
  await vi.advanceTimersByTimeAsync(30_001);
  expect(store.error).toBeNull();
  expect(store.isPlaying).toBe(false);
  expect(store.isBuffering).toBe(false);
  expect(store.isLoaded(track)).toBe(command === 'pause');
  store.dispose();
});

it('times out stalled resume and allows retry at the same position', async () => {
  vi.useFakeTimers();
  const store = new PlayerStore();
  vi.mocked(invoke).mockResolvedValue({ url: 'http://127.0.0.1/audio' });
  await store.loadTrack(track);
  await store.pause();
  const audio = AudioFixture.instances[0];
  audio.currentTime = 19;
  vi.spyOn(audio, 'play').mockReturnValueOnce(new Promise(() => {}));
  const resume = store.togglePlay();
  await vi.advanceTimersByTimeAsync(30_001);
  expect(await resume).toBe(false);
  expect(store.error).toContain('Could not change playback');
  expect(audio.paused).toBe(true);
  expect(await store.togglePlay()).toBe(true);
  expect(store.error).toBeNull();
  expect(audio.currentTime).toBe(19);
  store.dispose();
});

it('distinguishes buffering from loading and pausing preserves the playback position', async () => {
  vi.useFakeTimers();
  const store = new PlayerStore();
  vi.mocked(invoke).mockResolvedValue({ url: 'http://127.0.0.1/audio', provider: 'yt-dlp' });
  await store.loadTrack(track);
  const audio = AudioFixture.instances[0];
  audio.currentTime = 19;
  audio.ontimeupdate?.();
  audio.onwaiting?.();
  expect(store.playbackState).toBe('buffering');
  expect(store.isLoading).toBe(false);
  expect(store.currentTime).toBe(19);
  expect(await store.togglePlay()).toBe(false);
  expect(store.playbackState).toBe('paused');
  await vi.advanceTimersByTimeAsync(30_000);
  expect(AudioFixture.instances).toHaveLength(1);
  expect(store.currentTime).toBe(19);
  store.dispose();
});

it('recovers a silent stalled connection once at the current position and then reports error', async () => {
  vi.useFakeTimers();
  const store = new PlayerStore();
  vi.mocked(invoke).mockImplementation(async (_, args) => ({
    url: 'http://127.0.0.1/audio',
    provider: (args as any).excludedProvider ? 'newpipe' : 'yt-dlp',
  }));
  await store.loadTrack(track);
  AudioFixture.instances[0].currentTime = 27;
  AudioFixture.instances[0].ontimeupdate?.();
  await vi.advanceTimersByTimeAsync(4000);
  expect(store.playbackState).toBe('buffering');
  await vi.advanceTimersByTimeAsync(11000);
  expect(AudioFixture.instances).toHaveLength(2);
  expect(AudioFixture.instances[1].currentTime).toBe(27);
  expect(store.playbackState).toBe('playing');
  await vi.advanceTimersByTimeAsync(15000);
  expect(store.playbackState).toBe('error');
  expect(AudioFixture.instances).toHaveLength(2);
  expect(store.currentTime).toBe(27);
  expect(AudioFixture.instances[1].paused).toBe(true);
  store.dispose();
});

it('resolves fresh streams and supports pause, seek, volume and end notifications', async () => {
  const store = new PlayerStore();
  const ended = vi.fn();
  store.setOnTrackEnd(ended);
  vi.mocked(invoke).mockResolvedValue({
    url: 'http://127.0.0.1:1234/stream/token',
    provider: 'yt-dlp',
  });
  expect(await store.loadTrack(track)).toBe(true);
  expect(invoke).toHaveBeenCalledWith('resolve_stream', { youtubeId: 'abcdefghijk' });
  const audio = AudioFixture.instances[0];
  expect(store.isLoaded(track)).toBe(true);
  expect(await store.togglePlay()).toBe(false);
  expect(await store.togglePlay()).toBe(true);
  await store.seek(25, 'youtube:abcdefghijk');
  expect(audio.currentTime).toBe(25);
  store.setVolume(35);
  expect(audio.volume).toBe(0.35);
  audio.onended?.();
  audio.onended?.();
  expect(ended).toHaveBeenCalledExactlyOnceWith('youtube:abcdefghijk');
  expect(store.isFinished).toBe(true);
  audio.paused = true;
  expect(await store.seek(7, 'youtube:abcdefghijk')).toBe(true);
  expect(store.isFinished).toBe(false);
  expect(store.isPlaying).toBe(false);
  expect(audio.currentTime).toBe(7);
  expect(await store.togglePlay()).toBe(true);
  expect(AudioFixture.instances).toHaveLength(1);
  await store.loadTrack(track);
  expect(AudioFixture.instances).toHaveLength(2);
  store.dispose();
});
it('starts the cooldown only on full coverage and resets it when the source changes', async () => {
  vi.spyOn(Math, 'random').mockReturnValue(0);
  vi.useFakeTimers();
  const store = new PlayerStore();
  vi.mocked(invoke).mockResolvedValue({ url: '/audio', provider: 'yt-dlp' });
  await store.loadTrack(track);
  const audio = AudioFixture.instances[0];
  audio.buffered = { length: 1, start: () => 40, end: () => 60 };
  const clock = setInterval(() => { audio.currentTime += 1; }, 1000);
  audio.onprogress?.();
  await vi.advanceTimersByTimeAsync(6000);
  expect(store.canPrebuffer).toBe(false);
  audio.buffered = { length: 2, start: (i) => i ? 40 : 0, end: (i) => i ? 60 : 20 };
  audio.onprogress?.();
  await vi.advanceTimersByTimeAsync(5000);
  expect(store.canPrebuffer).toBe(false);
  audio.buffered = { length: 1, start: () => 0, end: () => 60 };
  audio.onprogress?.();
  await vi.advanceTimersByTimeAsync(9999);
  expect(store.canPrebuffer).toBe(false);
  await vi.advanceTimersByTimeAsync(1);
  expect(store.canPrebuffer).toBe(true);
  clearInterval(clock);
  await store.loadTrack(track);
  expect(store.canPrebuffer).toBe(false);
  store.dispose();
});

it('accepts a verified cache file even when the decoder has only a partial range', async () => {
  vi.spyOn(Math, 'random').mockReturnValue(0);
  vi.useFakeTimers();
  const store = new PlayerStore();
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === 'available_audio_ids' ? [track.youtubeId] : { url: '/audio', provider: 'yt-dlp' },
  );
  await store.loadTrack(track);
  store.checkPrebufferSource(track.youtubeId);
  await vi.advanceTimersByTimeAsync(0);
  await vi.advanceTimersByTimeAsync(9999);
  expect(store.canPrebuffer).toBe(false);
  await vi.advanceTimersByTimeAsync(1);
  expect(store.canPrebuffer).toBe(true);
  store.dispose();
});

it('adapts the next window to the last three network decoders and expires after twice its lead', async () => {
  vi.useFakeTimers();
  const store = new PlayerStore();
  let provider: string | null = 'yt-dlp';
  vi.mocked(invoke).mockImplementation(async () => ({ url: '/audio', provider }));
  expect(store.prebufferLead).toBe(20);
  for (const seconds of [10, 30, 35, 40]) {
    await store.pause();
    store.prepareNext(track);
    await vi.advanceTimersByTimeAsync(seconds * 1000);
    AudioFixture.instances.at(-1)!.oncanplay?.();
    await store.loadTrack(track);
  }
  expect(store.prebufferLead).toBe(45);
  provider = null;
  await store.pause();
  store.prepareNext(track);
  await vi.advanceTimersByTimeAsync(100);
  AudioFixture.instances.at(-1)!.oncanplay?.();
  await store.loadTrack(track);
  expect(store.prebufferLead).toBe(45);
  await store.pause();
  store.prepareNext(track);
  await vi.advanceTimersByTimeAsync(89_999);
  const pending = AudioFixture.instances.at(-1)!;
  expect(pending.src).toBe('/audio');
  await vi.advanceTimersByTimeAsync(1);
  expect(pending.src).toBe('');
  pending.oncanplay?.();
  await store.loadTrack(track);
  expect(store.prebufferLead).toBe(45);
  store.dispose();
});

it('keeps an in-flight preparation through the handoff instead of resolving again after two seconds', async () => {
  vi.useFakeTimers();
  const store = new PlayerStore();
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'prepare_stream') await new Promise((resolve) => setTimeout(resolve, 3500));
    return { url: '/audio', provider: 'yt-dlp' };
  });
  store.prepareNext(track);
  const loading = store.loadTrack(track);
  await vi.advanceTimersByTimeAsync(3500);
  expect(await loading).toBe(true);
  expect(invoke).not.toHaveBeenCalledWith('resolve_stream', expect.anything());
  store.dispose();
});

it('retains a full prebuffer until playback and releases its URL when unloaded', async () => {
  vi.useFakeTimers();
  const store = new PlayerStore();
  const url = '/full';
  vi.mocked(invoke).mockResolvedValue({ url, provider: 'yt-dlp', full: true });
  store.prepareNext(track, { mode: 'full', minKiB: 256, maxKiB: 1024 });
  await vi.advanceTimersByTimeAsync(7 * 3600 * 1000);
  expect(invoke).not.toHaveBeenCalledWith('cancel_prepared_stream', expect.anything());
  expect(await store.loadTrack(track)).toBe(true);
  expect(invoke).not.toHaveBeenCalledWith('resolve_stream', expect.anything());
  expect(store.canPrebuffer).toBe(false);
  await vi.advanceTimersByTimeAsync(12000);
  expect(store.canPrebuffer).toBe(true);
  store.dispose();
  expect(invoke).toHaveBeenCalledWith('release_full_stream', { url });
});

it('reuses a single prepared source and releases stale in-flight preparation', async () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === 'prepare_stream'
      ? { url: 'http://127.0.0.1/prepared', provider: 'yt-dlp' }
      : undefined,
  );
  store.prepareNext(track);
  store.prepareNext(track);
  await vi.waitFor(() => expect(AudioFixture.instances).toHaveLength(1));
  const prepared = AudioFixture.instances[0];
  expect(prepared.preload).toBe('auto');
  expect(prepared.paused).toBe(true);
  expect(vi.mocked(invoke).mock.calls.filter(([name]) => name === 'prepare_stream')).toHaveLength(
    1,
  );
  expect(await store.loadTrack(track)).toBe(true);
  expect(prepared.paused).toBe(false);
  expect(AudioFixture.instances[0].src).toBe('http://127.0.0.1/prepared');
  expect(invoke).not.toHaveBeenCalledWith('resolve_stream', expect.anything());
  expect(invoke).toHaveBeenCalledWith('consume_prepared_stream', expect.anything());
  expect(invoke).toHaveBeenCalledWith('confirm_stream_provider', { provider: 'yt-dlp', prepared: true });
  let finish!: (value: unknown) => void;
  vi.mocked(invoke).mockImplementation((command) =>
    command === 'prepare_stream'
      ? new Promise((resolve) => {
          finish = resolve;
        })
      : Promise.resolve(),
  );
  store.prepareNext(track);
  store.cancelPreparation();
  finish({ url: 'http://127.0.0.1/stale', provider: 'newpipe' });
  await Promise.resolve();
  expect(invoke).toHaveBeenCalledWith('cancel_prepared_stream', expect.anything());
  expect(AudioFixture.instances).toHaveLength(1);
  store.dispose();
});
it('unloads an already warmed decoder when the next track changes', async () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockResolvedValue({ url: '/prepared', provider: 'newpipe' });
  store.prepareNext(track);
  await vi.waitFor(() => expect(AudioFixture.instances).toHaveLength(1));
  const audio = AudioFixture.instances[0];
  expect(audio.src).toBe('/prepared');
  store.cancelPreparation();
  expect(audio.src).toBe('');
  expect(audio.paused).toBe(true);
  expect(invoke).toHaveBeenCalledWith('cancel_prepared_stream', expect.anything());
  store.dispose();
});
it('preserves the current YouTube playback when resolving another track fails', async () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === 'resolve_stream'
      ? { url: 'http://127.0.0.1/audio', provider: 'yt-dlp' }
      : undefined,
  );
  await store.loadTrack(track);
  vi.mocked(invoke).mockRejectedValue('offline');
  expect(
    await store.loadTrack({ ...track, id: 'youtube:12345678901', youtubeId: '12345678901' }),
  ).toBe(false);
  expect(store.isLoaded(track)).toBe(true);
  expect(store.isPlaying).toBe(true);
  store.dispose();
});
it('uses the same canonical playback path for managed offline tracks', async () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === 'resolve_stream' ? { url: 'http://127.0.0.1/offline', provider: null } : undefined,
  );
  const offline = { ...track, filePath: '/private/hash.opus', downloaded: true };
  await store.loadTrack(offline);
  expect(invoke).toHaveBeenCalledWith('resolve_stream', { youtubeId: track.youtubeId });
  expect(vi.mocked(invoke).mock.calls.some(([command]) => command === 'play_audio')).toBe(false);
  expect(store.isLoaded(track)).toBe(true);
  store.dispose();
});

it('does not start a stale resolved stream after Stop', async () => {
  const store = new PlayerStore();
  let resolve!: (stream: { url: string; provider: string }) => void;
  vi.mocked(invoke).mockImplementationOnce(
    () =>
      new Promise((done) => {
        resolve = done;
      }),
  );
  const pending = store.loadTrack(track);
  await vi.waitFor(() => expect(resolve).toBeTypeOf('function'));
  const stopping = store.stop();
  resolve({ url: 'http://127.0.0.1/stream/old', provider: 'yt-dlp' });
  expect(await pending).toBe(false);
  await stopping;
  expect(AudioFixture.instances).toEqual([]);
  expect(store.isPlaying).toBe(false);
  expect(store.isLoaded(track)).toBe(false);
  store.dispose();
});

it('retries a rejected audio source once through the alternate extractor', async () => {
  const store = new PlayerStore();
  const play = vi
    .spyOn(AudioFixture.prototype, 'play')
    .mockRejectedValueOnce(new Error('HTTP 403'));
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === 'resolve_stream'
      ? {
          url: 'http://127.0.0.1/audio',
          provider: (args as Record<string, unknown> | undefined)?.excludedProvider
            ? 'newpipe'
            : 'yt-dlp',
        }
      : undefined,
  );
  expect(await store.loadTrack(track)).toBe(true);
  expect(invoke).toHaveBeenCalledWith('resolve_stream', {
    youtubeId: track.youtubeId,
    excludedProvider: 'yt-dlp',
  });
  expect(AudioFixture.instances[0].src).toBe('');
  expect(AudioFixture.instances[1].paused).toBe(false);
  AudioFixture.instances[1].onerror?.();
  await Promise.resolve();
  expect(vi.mocked(invoke).mock.calls.filter(([name]) => name === 'resolve_stream')).toHaveLength(
    2,
  );
  expect(store.isFinished).toBe(true);
  play.mockRestore();
  store.dispose();
});

it.each(['pause', 'stop'] as const)('allows %s while a recovery resolver is still pending', async (action) => {
  const store = new PlayerStore();
  const pending = Promise.withResolvers<unknown>();
  vi.mocked(invoke)
    .mockResolvedValueOnce({ url: 'old', provider: 'yt-dlp' })
    .mockReturnValueOnce(pending.promise);
  await store.loadTrack(track);
  const audio = AudioFixture.instances[0];
  audio.onerror?.();
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(3));
  await store[action]();
  connectivity.source = 'unknown';
  pending.resolve({ url: 'late', provider: 'newpipe' });
  await pending.promise;
  expect(connectivity.source).toBe('unknown');
  expect(AudioFixture.instances).toHaveLength(1);
  expect(store.isBuffering).toBe(false);
  expect(audio.paused).toBe(true);
  if (action === 'pause') {
    expect(audio.onerror).toBeTypeOf('function');
    audio.onerror?.();
    await Promise.resolve();
    expect(invoke).toHaveBeenCalledTimes(3);
  }
  store.dispose();
});

it('logs the original prebuffer interruption and avoids repeating a rate-limited recovery', async () => {
  const store = new PlayerStore();
  const log = vi.spyOn(errorLog, 'recordError').mockImplementation(() => {});
  try {
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === 'prepare_stream') return { url: '/prepared', provider: 'newpipe' };
      if (command === 'resolve_stream') throw new Error('YtDlp: HTTP Error 429: Too Many Requests');
    });
    store.prepareNext(track);
    expect(await store.loadTrack(track)).toBe(true);
    const audio = AudioFixture.instances[0];
    audio.currentTime = 4.5;
    audio.onerror?.();
    await vi.waitFor(() => expect(store.isFinished).toBe(true));
    expect(vi.mocked(invoke).mock.calls.filter(([name]) => name === 'resolve_stream')).toHaveLength(1);
    expect(invoke).toHaveBeenCalledWith('resolve_stream', {
      youtubeId: track.youtubeId,
      excludedProvider: 'newpipe',
    });
    expect(log).toHaveBeenCalledWith(
      'Playback',
      expect.stringMatching(/Prebuffer \(newpipe\) at 4\.50s: Media error .*HTTP Error 429/),
      expect.any(String),
    );
  } finally {
    log.mockRestore();
    store.dispose();
  }
});

it('recovers a broken playing stream at the same position and stops retrying if both fail', async () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === 'resolve_stream'
      ? {
          url: 'http://127.0.0.1/audio',
          provider: (args as Record<string, unknown> | undefined)?.excludedProvider
            ? 'newpipe'
            : 'yt-dlp',
        }
      : undefined,
  );
  await store.loadTrack(track);
  const first = AudioFixture.instances[0];
  first.currentTime = 23;
  first.onerror?.();
  await vi.waitFor(() => expect(AudioFixture.instances).toHaveLength(2));
  await vi.waitFor(() => expect(store.isLoading).toBe(false));
  const backup = AudioFixture.instances[1];
  expect(backup.currentTime).toBe(23);
  expect(first.src).toBe('');
  expect(store.isPlaying).toBe(true);
  backup.onerror?.();
  await Promise.resolve();
  expect(vi.mocked(invoke).mock.calls.filter(([name]) => name === 'resolve_stream')).toHaveLength(
    2,
  );
  expect(store.isFinished).toBe(true);
  expect(store.error).toContain('Both audio sources');
  store.dispose();
});
it('bypasses an unreadable cached audio object and resolves a fresh stream', async () => {
  const store = new PlayerStore();
  const play = vi
    .spyOn(AudioFixture.prototype, 'play')
    .mockRejectedValueOnce(new Error('Unreadable cache'));
  vi.mocked(invoke).mockImplementation(async (command, args) =>
    command === 'resolve_stream'
      ? {
          url: 'http://127.0.0.1/audio',
          provider: (args as Record<string, unknown>)?.bypassCache ? 'newpipe' : null,
        }
      : undefined,
  );
  expect(await store.loadTrack(track)).toBe(true);
  expect(invoke).toHaveBeenCalledWith('resolve_stream', {
    youtubeId: track.youtubeId,
    bypassCache: true,
  });
  expect(AudioFixture.instances[0].src).toBe('');
  expect(store.isPlaying).toBe(true);
  play.mockRestore();
  store.dispose();
});

it('starts a freshly resolved source at the restored position before unmuting', async () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockResolvedValue({ url: 'http://127.0.0.1/new-token', provider: 'yt-dlp' });
  store.setVolume(35);
  expect(await store.loadTrack(track, 23)).toBe(true);
  expect(AudioFixture.instances[0].currentTime).toBe(23);
  expect(AudioFixture.instances[0].volume).toBe(0.35);
  expect(store.currentTime).toBe(23);
  store.restorePosition(5);
  expect(store.currentTime).toBe(23);
  store.dispose();
});

it('retries a failed prebuffer with a fresh ID and stops when the queue changes', async () => {
  const store = new PlayerStore();
  vi.useFakeTimers();
  vi.mocked(invoke).mockRejectedValue(new Error('Network disconnected'));
  try {
    store.prepareNext(track, { mode: 'full', minKiB: 256, maxKiB: 1024 });
    await vi.advanceTimersByTimeAsync(30_000);
    const requests = vi.mocked(invoke).mock.calls.filter(([name]) => name === 'prepare_stream');
    expect(requests).toHaveLength(2);
    expect(requests[0][1]).not.toEqual(requests[1][1]);
    store.cancelPreparation();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(vi.mocked(invoke).mock.calls.filter(([name]) => name === 'prepare_stream')).toHaveLength(2);
  } finally {
    store.dispose();
  }
});

it('resumes automatic playback at the interrupted position after reconnection', async () => {
  const store = new PlayerStore();
  vi.useFakeTimers();
  vi.mocked(invoke).mockResolvedValue({ url: '/audio', provider: 'yt-dlp' });
  try {
    await store.loadTrack(track, 0, undefined, true);
    const first = AudioFixture.instances[0];
    first.currentTime = 23;
    connectivity.online = false;
    first.onerror?.();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(AudioFixture.instances).toHaveLength(1);
    expect(store.isBuffering).toBe(true);
    connectivity.online = true; // Simulate recovery without a browser online event.
    await vi.advanceTimersByTimeAsync(30_000);
    expect(AudioFixture.instances[1].currentTime).toBe(23);
    expect(store.isPlaying).toBe(true);
  } finally {
    store.dispose();
  }
});
