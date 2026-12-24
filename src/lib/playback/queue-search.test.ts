import { afterEach, expect, it, vi } from 'vitest';
import type { Track } from '$lib/types/music';
import { searchQueue } from './queue-search';

const track = (id: string, title: string): Track => ({
  id,
  title,
  duration: 30,
  source: 'youtube',
  youtubeId: id,
});
afterEach(() => vi.useRealTimers());

it('searches metadata while retaining order and the positions of repeated tracks', async () => {
  const repeated = track('repeated001', 'Halo');
  const tracks = [
    track('other000001', 'Other'),
    repeated,
    { ...track('album000001', 'Song'), album: 'Halo', artist: 'Singer' },
    repeated,
  ];
  const results = await searchQueue(tracks, 'halo', new AbortController().signal);
  expect(results.map(({ index }) => index)).toEqual([1, 2, 3]);
  expect(results[0].track).toBe(repeated);
  expect(
    (await searchQueue(tracks, 'sngr', new AbortController().signal)).map(({ index }) => index),
  ).toEqual([2]);
});

it('matches current catalogue metadata without substituting duplicate queue entries', async () => {
  const original = track('repeated001', 'Original Title');
  const first = { ...original, queueEntryId: 'first' };
  const second = { ...original, queueEntryId: 'second' };
  const results = await searchQueue(
    [first, second],
    'edited',
    new AbortController().signal,
    () => ({ ...original, title: 'Edited Title' }),
  );
  expect(results.map(({ index, track }) => [index, track.queueEntryId])).toEqual([
    [0, 'first'],
    [1, 'second'],
  ]);
  expect(results[0].track).toBe(first);
  expect(results[1].track).toBe(second);
});

it.each([
  ['bync halo', true],
  ['beyonce', true],
  ['🎵光', true],
  ['xyz', false],
  ['', true],
])('matches the Unicode subsequences in %j', async (query, matches) => {
  const tracks = [{ ...track('music', '🎵月光 Halo'), artist: 'Beyoncé' }];
  const results = await searchQueue(tracks, query, new AbortController().signal);
  expect(results.length).toBe(matches ? 1 : 0);
});

it('yields between batches and discards a search cancelled while work is pending', async () => {
  vi.useFakeTimers();
  const controller = new AbortController();
  const tracks = Array.from({ length: 5000 }, (_, i) => track(String(i), 'Song'));
  const pending = searchQueue(tracks, 'song', controller.signal);
  let finished = false;
  void pending.then(() => {
    finished = true;
  });
  await Promise.resolve();
  expect(finished).toBe(false);
  await vi.advanceTimersToNextTimerAsync();
  controller.abort();
  await vi.runAllTimersAsync();
  expect(await pending).toEqual([]);
  expect(await searchQueue(tracks, 'song', controller.signal)).toEqual([]);
});
