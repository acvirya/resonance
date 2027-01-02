import { expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { PlayerStore } from './player.svelte';
import { isPlayable, trackIdentity } from '$lib/services/tracks';
import { connectivity } from '$lib/stores/connectivity.svelte';

const song = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube' as const,
  title: 'Song',
  duration: 10,
};

it.each(['stop', 'dispose'] as const)('returns to idle after %s following a failed load', async (method) => {
  const store = new PlayerStore();
  store.restorePosition(4);
  vi.mocked(invoke).mockReset().mockRejectedValue(new Error('Private video'));
  expect(await store.loadTrack(song)).toBe(false);
  expect(store.playbackState).toBe('error');
  expect(store.failureTrackIdentity).toBe(trackIdentity(song));
  await store[method]();
  expect(store.playbackState).toBe('idle');
  expect(store.currentTime).toBe(0);
  expect(store.error).toBeNull();
  expect(store.failure).toBeNull();
  expect(store.failureTrackIdentity).toBeNull();
});

it.each([32, 0])('starts at the requested volume (%s) and restored position', async (volume) => {
  const store = new PlayerStore();
  const starts: { volume: number; position: number }[] = [];
  const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockImplementation(async function (
    this: HTMLMediaElement,
  ) {
    starts.push({ volume: this.volume, position: this.currentTime });
  });
  const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  const load = vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
  vi.mocked(invoke).mockReset().mockResolvedValue({ url: '/audio', provider: null });
  try {
    store.setVolume(volume);
    expect(await store.loadTrack(song, 2)).toBe(true);
    expect(starts).toEqual([{ volume: volume / 100, position: 2 }]);
  } finally {
    store.dispose();
    play.mockRestore();
    pause.mockRestore();
    load.mockRestore();
  }
});

it('does not re-resolve the audio when Chromium suspends playback to save power', async () => {
  const store = new PlayerStore();
  const play = vi.spyOn(HTMLMediaElement.prototype, 'play')
    .mockRejectedValue(new DOMException('Playback was paused to save power.', 'AbortError'));
  const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  const load = vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
  vi.mocked(invoke).mockReset().mockResolvedValue({ url: '/audio', provider: null });
  try {
    store.setVolume(0);
    expect(await store.loadTrack(song)).toBe(false);
    expect(store.error).toContain('paused to save power');
    expect(invoke).toHaveBeenCalledExactlyOnceWith('resolve_stream', { youtubeId: song.youtubeId });
    expect(play).toHaveBeenCalledOnce();
  } finally {
    store.dispose();
    play.mockRestore();
    pause.mockRestore();
    load.mockRestore();
  }
});

it.each([false, true])(
  'delivers the active track end after a failed switch (ended during switch: %s)',
  async (duringSwitch) => {
    const store = new PlayerStore();
    const ended = vi.fn();
    let element!: HTMLMediaElement;
    let fail!: (error: Error) => void;
    const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockImplementation(async function (
      this: HTMLMediaElement,
    ) {
      element = this;
    });
    const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
    const load = vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
    vi.mocked(invoke)
      .mockReset()
      .mockResolvedValueOnce({ url: '/audio', provider: null })
      .mockImplementationOnce(() => new Promise((_, reject) => (fail = reject)));
    try {
      store.setOnTrackEnd(ended);
      expect(await store.loadTrack(song)).toBe(true);
      const switching = store.loadTrack({
        ...song,
        id: 'youtube:other______',
        youtubeId: 'other______',
      });
      await vi.waitFor(() => expect(fail).toBeDefined());
      if (duringSwitch) element.dispatchEvent(new Event('ended'));
      fail(new Error('Private video'));
      expect(await switching).toBe(false);
      if (!duringSwitch) element.dispatchEvent(new Event('ended'));
      await vi.waitFor(() => expect(ended).toHaveBeenCalledWith(song.id));
      expect(ended).toHaveBeenCalledOnce();
      expect(store.isFinished).toBe(true);
    } finally {
      store.dispose();
      play.mockRestore();
      pause.mockRestore();
      load.mockRestore();
    }
  },
);

it('ignores a late resolver failure after stop without retrying or reporting an outage', async () => {
  const store = new PlayerStore();
  let fail!: (error: Error) => void;
  const source = connectivity.source;
  connectivity.source = 'unknown';
  vi.mocked(invoke)
    .mockReset()
    .mockImplementationOnce(() => new Promise((_, reject) => (fail = reject)));
  try {
    const loading = store.loadTrack(song);
    await vi.waitFor(() => expect(fail).toBeDefined());
    const stopped = store.stop();
    fail(new Error('network timeout'));
    expect(await loading).toBe(false);
    await stopped;
    expect(store.error).toBeNull();
    expect(connectivity.source).toBe('unknown');
    expect(invoke).toHaveBeenCalledOnce();
  } finally {
    connectivity.source = source;
    store.dispose();
  }
});

it('can switch to a newer selection before the superseded resolver returns', async () => {
  const store = new PlayerStore();
  const latest = { ...song, id: 'youtube:other______', youtubeId: 'other______' };
  const play = vi.spyOn(HTMLMediaElement.prototype, 'play').mockResolvedValue();
  const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  const load = vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
  const delayed = Promise.withResolvers<{ url: string; provider: null }>();
  vi.mocked(invoke).mockReset().mockReturnValueOnce(delayed.promise)
    .mockResolvedValueOnce({ url: '/latest', provider: null });
  try {
    const first = store.loadTrack(song);
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledOnce());
    const second = store.loadTrack(latest);
    expect(await first).toBe(false);
    expect(await second).toBe(true);
    delayed.resolve({ url: '/stale', provider: null });
    await Promise.resolve();
    expect(play).toHaveBeenCalledOnce();
    expect(store.isLoaded(latest)).toBe(true);
    expect(store.error).toBeNull();
  } finally {
    store.dispose();
    play.mockRestore();
    pause.mockRestore();
    load.mockRestore();
  }
});
it('rejects arbitrary external audio and uses source identity even when a managed path exists', async () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockReset();
  expect(
    await store.loadTrack({
      id: 'external',
      source: 'local',
      title: 'External',
      duration: 10,
      filePath: '/external.wav',
    }),
  ).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
  const track = {
    id: 'youtube:abcdefghijk',
    youtubeId: 'abcdefghijk',
    source: 'youtube' as const,
    title: 'Song',
    duration: 10,
    filePath: '/private/hash.opus',
  };
  expect(isPlayable(track)).toBe(true);
  expect(trackIdentity(track)).toBe('youtube:abcdefghijk');
  store.dispose();
});
it('clamps volume and rejects stale seeks before resolving any source', async () => {
  const store = new PlayerStore();
  expect(await store.seek(2, 'youtube:other______')).toBe(false);
  store.setVolume(500);
  expect(store.volume).toBe(100);
  store.setVolume(NaN);
  expect(store.volume).toBe(100);
  store.dispose();
});

it('restores a position without requesting or playing audio', () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockClear();
  store.restorePosition(23);
  store.restorePosition(NaN);
  expect(store.currentTime).toBe(23);
  expect(store.isPlaying).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
  store.dispose();
});

it('restores saved volume only when the user has not set it during startup', () => {
  const store = new PlayerStore();
  store.restoreVolume(40);
  expect(store.volume).toBe(40);
  store.setVolume(0);
  store.restoreVolume(90);
  expect(store.volume).toBe(0);
  store.dispose();
});

it.each([null, 'yt-dlp'])('re-resolves a stale prepared source without bypassing saved audio (%s)', async (provider) => {
  const store = new PlayerStore();
  const play = vi.spyOn(HTMLMediaElement.prototype, 'play')
    .mockRejectedValueOnce(new Error('Expired stream'))
    .mockResolvedValueOnce(undefined);
  const pause = vi.spyOn(HTMLMediaElement.prototype, 'pause').mockImplementation(() => {});
  const load = vi.spyOn(HTMLMediaElement.prototype, 'load').mockImplementation(() => {});
  vi.mocked(invoke).mockReset().mockImplementation(async (command) => {
    if (command === 'prepare_stream') return { url: '/expired', provider };
    if (command === 'resolve_stream') return { url: '/saved', provider: null };
  });
  try {
    store.prepareNext(song);
    expect(await store.loadTrack(song)).toBe(true);
    expect(invoke).toHaveBeenCalledWith('resolve_stream', {
      youtubeId: song.youtubeId,
      ...(provider ? { excludedProvider: provider } : {}),
    });
    expect(play).toHaveBeenCalledTimes(2);
  } finally {
    store.dispose();
    play.mockRestore();
    pause.mockRestore();
    load.mockRestore();
  }
});

it('does not resolve a private video again after prebuffering', async () => {
  const store = new PlayerStore();
  vi.mocked(invoke).mockReset().mockImplementation(async (command) => {
    if (command === 'prepare_stream') throw new Error('PrivateContentException');
  });
  try {
    store.prepareNext(song);
    expect(await store.loadTrack(song)).toBe(false);
    expect(store.failure?.code).toBe('private');
    expect(vi.mocked(invoke).mock.calls.some(([command]) => command === 'resolve_stream')).toBe(false);
  } finally {
    store.dispose();
  }
});

it('resumes automatic resolution on reconnect without spending its provider retry', async () => {
  const store = new PlayerStore();
  const disconnect = connectivity.connect();
  vi.useFakeTimers();
  vi.mocked(invoke).mockReset()
    .mockRejectedValueOnce(new Error('HTTP 503'))
    .mockRejectedValueOnce(new Error('Connection reset'))
    .mockRejectedValueOnce(new Error('Private video'));
  try {
    const loading = store.loadTrack(song, 0, undefined, true);
    await vi.advanceTimersByTimeAsync(500);
    expect(invoke).toHaveBeenCalledTimes(2);
    window.dispatchEvent(new Event('online'));
    expect(await loading).toBe(false);
    expect(store.failure?.code).toBe('private');
    expect(invoke).toHaveBeenCalledTimes(3);
  } finally {
    disconnect();
    store.dispose();
    vi.useRealTimers();
  }
});
