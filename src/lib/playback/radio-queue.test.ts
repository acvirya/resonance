import { beforeEach, expect, it, vi } from 'vitest';
import type { Track } from '$lib/types/music';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { RadioQueue } from './radio-queue.svelte';
import { sanitizeRadioSnapshot } from './radio-session';

function song(index: number): Track {
  const youtubeId = String(index).padStart(11, '0');
  return {
    id: `youtube:${youtubeId}`,
    youtubeId,
    title: `Song ${index}`,
    source: 'youtube',
    duration: 120,
  };
}

beforeEach(() => {
  connectivity.online = true;
});

it('validates saved recommendations and drops duplicate tracks and private media locations', () => {
  const track = { ...song(1), filePath: 'private.opus', coverUrl: 'https://localhost/cover' };
  expect(sanitizeRadioSnapshot({ mode: 'offline', seed: 'invalid' })).toBeUndefined();
  const saved = sanitizeRadioSnapshot({
    mode: 'radio', seed: song(0).youtubeId, suggestions: [null, track, track],
    backlog: [track, song(2)], recent: [track.youtubeId, track.youtubeId, 'invalid'],
    continuation: 'next', noProgress: -1,
  });
  expect(saved).toMatchObject({
    mode: 'radio', youtubeId: song(0).youtubeId, suggestions: [song(1)],
    backlog: [song(2)], recent: [track.youtubeId], continuation: 'next', noProgress: 0,
  });
  expect(saved?.suggestions[0]).not.toHaveProperty('filePath');
  expect(saved?.suggestions[0]).not.toHaveProperty('coverUrl');
});

it('restores suggestions and resumes the saved radio continuation without replaying queued tracks', async () => {
  const seed = song(0);
  const fetchInitial = vi.fn().mockResolvedValue({
    tracks: Array.from({ length: 13 }, (_, index) => song(index + 1)),
    continuation: 'next',
  });
  const original = new RadioQueue(fetchInitial);
  original.reset(seed.youtubeId!);
  await original.waitForNext();
  original.take(song(1));
  original.recordPlayed(song(1));

  const snapshot = sanitizeRadioSnapshot(JSON.parse(JSON.stringify(original.snapshot())));
  expect(snapshot?.suggestions.map((track) => track.title)).toEqual(original.suggestions.map((track) => track.title));
  const fetchNext = vi.fn().mockResolvedValue({ tracks: [song(1), song(14)], continuation: null });
  const restored = new RadioQueue(fetchNext);
  restored.updateQueue([seed, song(1), song(3)]);
  restored.restore(snapshot!, song(1));
  expect(restored.suggestions[0].title).toBe('Song 2');
  expect(restored.suggestions.some((track) => track.youtubeId === song(3).youtubeId)).toBe(false);
  expect(fetchNext).not.toHaveBeenCalled();
  for (const track of [...restored.suggestions, song(13)])
    restored.take(track);
  await vi.waitFor(() => expect(restored.suggestions.map((track) => track.title)).toEqual(['Song 14']));
  expect(fetchNext).toHaveBeenNthCalledWith(1, seed.youtubeId, 'next');
  expect(fetchNext).toHaveBeenNthCalledWith(2, song(1).youtubeId, null);
});

it('restores local recommendations and refills them using the last played suggestion', async () => {
  const seed = song(0);
  const original = new RadioQueue(vi.fn(), vi.fn().mockResolvedValue({
    tracks: [song(1), song(2)], reason: null,
  }));
  original.configureOffline(true, 1, 1, 0.8);
  original.setMode('offline', seed);
  await original.waitForNext();
  original.take(song(1));
  original.recordPlayed(song(1));

  const fetchLocal = vi.fn().mockResolvedValue({ tracks: [song(3)], reason: null });
  const saved = sanitizeRadioSnapshot(original.snapshot())!;
  expect(saved).toMatchObject({ mode: 'offline', batchOnline: true });
  const restored = new RadioQueue(vi.fn(), fetchLocal);
  restored.configureOffline(true, 1, 1, 0.8);
  restored.updateQueue([seed, song(1)]);
  restored.restore(saved, song(1));
  expect(restored.mode).toBe('offline');
  expect(restored.suggestions.map((track) => track.title)).toEqual(['Song 2']);
  expect(fetchLocal).not.toHaveBeenCalled();
  restored.take(song(2));
  restored.recordPlayed(song(2));
  restored.prepareLocal(song(2), false);
  await restored.waitForNext();
  expect(restored.suggestions).toEqual([]);
  restored.prepareLocal(song(2), true);
  expect(restored.suggestions).toEqual([song(3)]);
  expect(fetchLocal.mock.calls[0][0]).toBe(song(2).youtubeId);
});

it('refills exactly once from the last recommendation played and publishes at queue exhaustion', async () => {
  const fetchRadio = vi.fn();
  const fetchLocal = vi.fn()
    .mockResolvedValueOnce({ tracks: [song(1), song(2)], reason: null })
    .mockResolvedValueOnce({ tracks: [song(1), song(3)], reason: null });
  const radio = new RadioQueue(fetchRadio, fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline');
  radio.reset(song(0).youtubeId!);
  expect(fetchLocal).not.toHaveBeenCalled();
  radio.recordPlayed(song(0));
  await radio.waitForNext();
  expect(radio.take(song(1))).toEqual(song(1));
  radio.recordPlayed(song(1));
  expect(radio.take(song(2))).toEqual(song(2));
  radio.recordPlayed(song(2));
  radio.prepareLocal(song(2), false);
  await radio.waitForNext();
  expect(radio.suggestions).toEqual([]);
  radio.prepareLocal(song(2), true);
  radio.prepareLocal(song(2), true);
  expect(radio.suggestions).toEqual([song(3)]);
  expect(fetchLocal.mock.calls.map(([seed]) => seed)).toEqual([song(0).youtubeId, song(2).youtubeId]);
  expect(fetchRadio).not.toHaveBeenCalled();
});

it('keeps the batch ID for retry and the published order across arousal changes', async () => {
  const fetchLocal = vi.fn()
    .mockRejectedValueOnce(new Error('temporary failure'))
    .mockResolvedValueOnce({ tracks: [song(1), song(2)], reason: null })
    .mockResolvedValueOnce({ tracks: [song(3)], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline', song(0));
  await radio.waitForNext();
  expect(radio.phase).toBe('error');
  radio.retry();
  await radio.waitForNext();
  expect(fetchLocal.mock.calls[1][3]).toBe(fetchLocal.mock.calls[0][3]);
  radio.configureOffline(true, 2, 2, 0.8);
  expect(radio.suggestions).toEqual([song(1), song(2)]);
  expect(fetchLocal).toHaveBeenCalledTimes(2);
  for (const track of [song(1), song(2)]) {
    radio.take(track);
    radio.recordPlayed(track);
  }
  radio.prepareLocal(song(2), true);
  await radio.waitForNext();
  expect(fetchLocal.mock.calls[2][3]).not.toBe(fetchLocal.mock.calls[1][3]);
  expect(radio.suggestions).toEqual([song(3)]);
});

it('discards a stale local result when switching sources and clears results when disabled', async () => {
  let complete!: (response: { tracks: Track[]; reason: null }) => void;
  const fetchLocal = vi.fn().mockReturnValueOnce(new Promise((resolve) => { complete = resolve; }));
  const fetchRadio = vi.fn().mockResolvedValue({ tracks: [song(2)], continuation: null });
  const radio = new RadioQueue(fetchRadio, fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline', song(0));
  radio.configureOffline(false, 1, 1, 0.8);
  complete({ tracks: [song(1)], reason: null });
  await radio.waitForNext();
  expect(radio.mode).toBe('radio');
  expect(radio.suggestions).toEqual([song(2)]);
  expect(fetchRadio).toHaveBeenCalledTimes(1);
});

function removedFromCollections(...indices: number[]): Track[] {
  return indices.map((index) => ({ ...song(index), inLibrary: false }));
}

it('keeps the offline batch in order when a queue entry or suggestion leaves Collections', async () => {
  const fetchLocal = vi.fn()
    .mockResolvedValue({ tracks: [song(1), song(2), song(3)], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.updateQueue([song(0), song(4)]);
  radio.setMode('offline', song(0));
  await radio.waitForNext();

  const original = radio.suggestions;
  radio.removeLocalCandidates(removedFromCollections(0, 4));
  expect(radio.suggestions).toBe(original);
  radio.removeLocalCandidates(removedFromCollections(2));
  expect(radio.suggestions).toEqual([song(1), song(3)]);
  expect(radio.seedId).toBe(song(0).youtubeId);
  expect(fetchLocal).toHaveBeenCalledTimes(1);
});

it('refills only an emptied batch and filters removals made while the request is pending', async () => {
  type Page = { tracks: Track[]; reason: null };
  let finish!: (page: Page) => void;
  const fetchLocal = vi.fn()
    .mockResolvedValueOnce({ tracks: [song(1)], reason: null })
    .mockImplementationOnce(() => new Promise<Page>((resolve) => { finish = resolve; }));
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline', song(0));
  await radio.waitForNext();

  radio.removeLocalCandidates(removedFromCollections(1));
  expect(radio.suggestions).toEqual([]);
  radio.removeLocalCandidates(removedFromCollections(2));
  finish({ tracks: [song(2), song(3)], reason: null });
  await radio.waitForNext();
  expect(radio.suggestions).toEqual([song(3)]);
  expect(fetchLocal).toHaveBeenCalledTimes(2);
});

it('prunes a removed candidate from the prefetched offline batch before publishing it', async () => {
  const fetchLocal = vi.fn()
    .mockResolvedValueOnce({ tracks: [song(1)], reason: null })
    .mockResolvedValueOnce({ tracks: [song(2), song(3)], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline', song(0));
  await radio.waitForNext();
  radio.take(song(1));
  radio.recordPlayed(song(1));
  radio.prepareLocal(song(1), false);
  await radio.waitForNext();

  radio.removeLocalCandidates(removedFromCollections(2));
  radio.prepareLocal(song(1), true);
  expect(radio.suggestions).toEqual([song(3)]);
  expect(fetchLocal).toHaveBeenCalledTimes(2);
});

it('restarts an unpublished local request if connectivity changes while it is running', async () => {
  type Page = { tracks: Track[]; reason: null };
  let finish!: (page: Page) => void;
  const fetchLocal = vi.fn()
    .mockImplementationOnce(() => new Promise<Page>((resolve) => { finish = resolve; }))
    .mockResolvedValueOnce({ tracks: [song(2)], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline', song(0));
  const ready = radio.waitForNext();

  connectivity.online = false;
  finish({ tracks: [song(1)], reason: null });
  await ready;

  expect(radio.suggestions).toEqual([song(2)]);
  expect(fetchLocal.mock.calls.map(([, , online]) => online)).toEqual([true, false]);
});

it('retries a failed local batch from the same seed without replacing suggestions', async () => {
  const fetchLocal = vi.fn()
    .mockRejectedValueOnce(new Error('temporarily unavailable'))
    .mockResolvedValueOnce({ tracks: [song(1), song(2)], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline', song(0));
  await radio.waitForNext();
  expect(radio.phase).toBe('error');

  radio.retry();
  await radio.waitForNext();
  radio.retry();
  expect(radio.suggestions).toEqual([song(1), song(2)]);
  expect(fetchLocal.mock.calls.map(([seed]) => seed)).toEqual([song(0).youtubeId, song(0).youtubeId]);
});

it('applies an arousal range change to the next local batch', async () => {
  const fetchLocal = vi.fn()
    .mockResolvedValueOnce({ tracks: [song(1), song(2)], reason: null })
    .mockResolvedValueOnce({ tracks: [song(3)], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline', song(0));
  await radio.waitForNext();
  radio.configureOffline(true, 2, 2, 0.8);

  expect(radio.suggestions).toEqual([song(1), song(2)]);
  expect(fetchLocal).toHaveBeenCalledTimes(1);
  for (const track of [...radio.suggestions]) {
    radio.take(track);
    radio.recordPlayed(track);
  }
  radio.prepareLocal(song(2), true);
  await radio.waitForNext();
  expect(radio.suggestions).toEqual([song(3)]);
  expect(fetchLocal.mock.calls.at(-1)?.[0]).toBe(song(2).youtubeId);
});

it('releases the old wait and dispatches only the latest offline seed after a queue replacement', async () => {
  let finish!: (response: { tracks: Track[]; reason: null }) => void;
  const fetchLocal = vi.fn()
    .mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }))
    .mockResolvedValueOnce({ tracks: [song(6)], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline', song(0));
  const oldWait = radio.waitForNext();

  radio.reset(null);
  radio.recordPlayed(song(1));
  radio.reset(null);
  radio.recordPlayed(song(2));
  radio.updateQueue([song(2), song(4)]);
  await oldWait;
  expect(fetchLocal).toHaveBeenCalledTimes(1);

  finish({ tracks: [song(5)], reason: null });
  await radio.waitForNext();
  expect(radio.suggestions).toEqual([song(6)]);
  expect(fetchLocal.mock.calls.map(([seed]) => seed)).toEqual([song(0).youtubeId, song(2).youtubeId]);
  expect(fetchLocal.mock.calls[1][1]).toContain(song(4).youtubeId);
});

it('keeps a small visible queue, continues with the same seed, and deduplicates across pages', async () => {
  const seed = song(0);
  const manual = song(1);
  const firstPage = Array.from({ length: 12 }, (_, i) => song(i + 2));
  const fetchPage = vi
    .fn()
    .mockResolvedValueOnce({ tracks: [seed, manual, ...firstPage], continuation: 'page2' })
    .mockResolvedValueOnce({
      tracks: [firstPage[0], manual, song(14), song(15)],
      continuation: 'page3',
    });
  const radio = new RadioQueue(fetchPage);
  radio.updateQueue([seed, manual]);
  radio.reset(seed.youtubeId!);
  await vi.waitFor(() => expect(radio.suggestions).toEqual(firstPage.slice(0, 10)));

  for (const track of firstPage.slice(0, 9)) expect(radio.take(track)).toEqual(track);
  expect(fetchPage).toHaveBeenCalledTimes(1);
  expect(radio.take(firstPage[9])).toEqual(firstPage[9]);
  await vi.waitFor(() =>
    expect(radio.suggestions).toEqual([...firstPage.slice(10), song(14), song(15)]),
  );
  expect(fetchPage.mock.calls).toEqual([
    [seed.youtubeId, null],
    [seed.youtubeId, 'page2'],
  ]);

  radio.updateQueue([manual, song(14)]);
  expect(radio.suggestions).not.toContainEqual(song(14));
});

it('keeps only the latest seed when replacements race an in-flight request', async () => {
  type Page = { tracks: Track[]; continuation: string | null };
  let finish!: (page: Page) => void;
  const fetchPage = vi
    .fn()
    .mockImplementationOnce(
      () =>
        new Promise<Page>((resolve) => {
          finish = resolve;
        }),
    )
    .mockResolvedValueOnce({ tracks: [song(6)], continuation: null });
  const radio = new RadioQueue(fetchPage);
  radio.reset(song(0).youtubeId!);
  const waiting = radio.waitForNext();
  radio.reset(song(1).youtubeId!);
  radio.reset(song(2).youtubeId!);
  await waiting;
  expect(fetchPage).toHaveBeenCalledTimes(1);
  expect(radio.suggestions).toEqual([]);
  finish({ tracks: [song(5)], continuation: null });

  await vi.waitFor(() => expect(radio.suggestions).toEqual([song(6)]));
  expect(fetchPage.mock.calls).toEqual([
    [song(0).youtubeId, null],
    [song(2).youtubeId, null],
  ]);
  radio.reset(null);
  expect(radio.suggestions).toEqual([]);
  expect(radio.phase).toBe('idle');
});

it('restarts an exhausted radio from a successfully played track and stops on duplicate pages', async () => {
  const seed = song(0);
  const picked = song(1);
  const fetchPage = vi
    .fn()
    .mockResolvedValueOnce({ tracks: [picked], continuation: null })
    .mockResolvedValueOnce({ tracks: [picked], continuation: 'duplicate-2' })
    .mockResolvedValueOnce({ tracks: [picked], continuation: 'duplicate-3' })
    .mockResolvedValueOnce({ tracks: [picked], continuation: 'duplicate-4' });
  const radio = new RadioQueue(fetchPage);
  radio.reset(seed.youtubeId!);
  await vi.waitFor(() => expect(radio.suggestions).toEqual([picked]));
  radio.take(picked);
  expect(radio.phase).toBe('empty');
  expect(fetchPage).toHaveBeenCalledTimes(1);

  radio.recordPlayed(picked);
  await vi.waitFor(() => expect(radio.phase).toBe('empty'));
  expect(fetchPage.mock.calls).toEqual([
    [seed.youtubeId, null],
    [picked.youtubeId, null],
    [picked.youtubeId, 'duplicate-2'],
    [picked.youtubeId, 'duplicate-3'],
  ]);
});

it('continues waiting through a duplicate-only page within the allowance for a short track', async () => {
  const seed = song(0);
  const pick = song(1);
  const fetchPage = vi
    .fn()
    .mockResolvedValueOnce({ tracks: [seed], continuation: 'page2' })
    .mockResolvedValueOnce({ tracks: [pick], continuation: null });
  const radio = new RadioQueue(fetchPage);
  radio.reset(seed.youtubeId!);
  await radio.waitForNext();
  expect(radio.suggestions).toEqual([pick]);
});

it('defers an offline seed and retries a failed request without dropping existing suggestions', async () => {
  const seed = song(0);
  const fetchPage = vi
    .fn()
    .mockRejectedValueOnce(new Error('offline'))
    .mockResolvedValueOnce({ tracks: [song(1), song(2), song(3)], continuation: 'page2' })
    .mockRejectedValueOnce(new Error('timeout'))
    .mockResolvedValueOnce({ tracks: [song(4)], continuation: null });
  const radio = new RadioQueue(fetchPage);
  connectivity.online = false;
  radio.reset(seed.youtubeId!);
  expect(fetchPage).not.toHaveBeenCalled();
  connectivity.online = true;
  radio.retry();
  try {
    vi.useFakeTimers();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(radio.suggestions).toEqual([song(1), song(2), song(3)]);
    radio.take(song(1));
    await vi.advanceTimersByTimeAsync(0);
    expect(fetchPage).toHaveBeenCalledTimes(3);
    expect(radio.suggestions).toEqual([song(2), song(3)]);
    await vi.advanceTimersByTimeAsync(30_000);
    expect(radio.suggestions).toEqual([song(2), song(3), song(4)]);
  } finally {
    vi.useRealTimers();
  }
  expect(fetchPage.mock.calls.at(-1)).toEqual([seed.youtubeId, 'page2']);
});
