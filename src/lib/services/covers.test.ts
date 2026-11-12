import { expect, it, vi } from 'vitest';
import { CoverLoader } from './covers';

it('limits concurrent disk reads, deduplicates requests and skips abandoned queued rows', async () => {
  const finish = new Map<string, (value: string | null) => void>();
  const read = vi.fn(
    (path: string) =>
      new Promise<string | null>((resolve) => {
        finish.set(path, resolve);
      }),
  );
  const loader = new CoverLoader(read, 2);
  const first = loader.load('first');
  expect(loader.load('first')).toBe(first);
  const second = loader.load('second');
  const abort = new AbortController();
  const skipped = loader.load('skipped', abort.signal);
  const queued = loader.load('queued');
  abort.abort();
  expect(read).toHaveBeenCalledTimes(2);
  finish.get('first')!('cover');
  await first;
  expect(await skipped).toBeNull();
  expect(read.mock.calls.map(([path]) => path)).toEqual(['first', 'second', 'queued']);
  finish.get('second')!(null);
  finish.get('queued')!(null);
  await Promise.all([second, queued]);
  expect(await loader.load('first')).toBe('cover');
  expect(read).toHaveBeenCalledTimes(3);
});

it('evicts least recently used entries by bytes and count and never caches oversized covers', async () => {
  const read = vi.fn(async (path: string) => (path === 'large' ? 'x'.repeat(100) : 'abc'));
  const loader = new CoverLoader(read, 4, 12, 2);
  await loader.load('a');
  await loader.load('b');
  await loader.load('a');
  await loader.load('c');
  await loader.load('a');
  expect(read.mock.calls.map(([path]) => path)).toEqual(['a', 'b', 'c']);
  await loader.load('b');
  await loader.load('large');
  await loader.load('large');
  expect(read.mock.calls.map(([path]) => path)).toEqual(['a', 'b', 'c', 'b', 'large', 'large']);
  const missing = vi.fn(async () => null);
  const emptyCache = new CoverLoader(missing, 4, 12, 1);
  await emptyCache.load('a');
  await emptyCache.load('b');
  await emptyCache.load('a');
  expect(missing).toHaveBeenCalledTimes(3);
});

it('releases a failed read slot and allows a retry instead of caching a transient error', async () => {
  const read = vi.fn().mockRejectedValueOnce('read failed').mockResolvedValue('recovered');
  const loader = new CoverLoader(read, 1);
  expect(await loader.load('a')).toBeNull();
  expect(await loader.load('a')).toBe('recovered');
});

it('retries a missing cover after a cache object gains a downloaded sidecar', async () => {
  const read = vi.fn().mockResolvedValueOnce(null).mockResolvedValue('sidecar');
  const loader = new CoverLoader(read);
  expect(await loader.load('video')).toBeNull();
  expect(await loader.load('video')).toBe('sidecar');
  expect(read).toHaveBeenCalledTimes(2);
});
