import { beforeEach, expect, it, vi } from 'vitest';
import type { Track } from '$lib/types/music';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { RadioQueue } from './radio-queue.svelte';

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
  await vi.waitFor(() => expect(radio.phase).toBe('error'));
  radio.retry();
  await vi.waitFor(() => expect(radio.suggestions).toEqual([song(1), song(2), song(3)]));
  radio.take(song(1));
  await vi.waitFor(() => expect(fetchPage).toHaveBeenCalledTimes(3));
  await Promise.resolve();
  expect(radio.suggestions).toEqual([song(2), song(3)]);
  radio.retry();
  await vi.waitFor(() => expect(radio.suggestions).toEqual([song(2), song(3), song(4)]));
  expect(fetchPage.mock.calls.at(-1)).toEqual([seed.youtubeId, 'page2']);
});
