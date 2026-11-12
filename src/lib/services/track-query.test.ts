import { expect, it } from 'vitest';
import { TrackIndex } from './track-query';

it('indexes accented metadata, multiple words and natural title order', () => {
  const index = new TrackIndex([
    { id: 'b', title: 'Song 10', artist: 'Beyoncé', album: 'Halo', duration: 20 },
    { id: 'a', title: 'Song 2', duration: 10 },
    { id: 'c', title: 'Other', artist: 'Ada', duration: 30 },
  ]);
  expect([...index.query('bync halo')]).toEqual([0]);
  expect([...index.query('song')]).toEqual([1, 0]);
  expect([...index.query('', 'artist', 'asc')]).toEqual([2, 0, 1]);
  expect([...index.query('', 'artist', 'desc')]).toEqual([0, 2, 1]);
  expect([...index.query('', 'duration', 'desc')]).toEqual([2, 0, 1]);
  expect([...index.query('absent')]).toEqual([]);
});

it('normalizes mixed timestamps and returns correct indices for 20,000 tracks', () => {
  const tracks = Array.from({ length: 20_000 }, (_, i) => ({
    id: String(i),
    title: `Song ${i}`,
    artist: i === 19_999 ? 'Needle' : 'Artist',
    duration: i,
    dateAdded: i === 0 ? 1_700_000_000 : 1_700_000_001_000,
  }));
  const index = new TrackIndex(tracks);
  expect(index.query('')).toHaveLength(20_000);
  expect([...index.query('ndl')]).toEqual([19_999]);
  expect(index.query('', 'dateAdded', 'asc')[0]).toBe(0);
  expect(index.query('', 'dateAdded', 'desc').at(-1)).toBe(0);
});
