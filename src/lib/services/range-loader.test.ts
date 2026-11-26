import { expect, it, vi } from 'vitest';
import { RangeLoader } from './range-loader.svelte';

function rows(offset: number, total = 100000) {
  return {
    items: Array.from({ length: Math.max(0, Math.min(200, total - offset)) }, (_, i) => offset + i),
    total,
    metadata: total,
  };
}

it('jumps directly, deduplicates simultaneous reads, caches backtracking and evicts old ranges', async () => {
  const loader = new RangeLoader<number, number>(200, 3);
  const query = vi.fn(async (offset: number) => rows(offset));
  loader.reset(query, 0);
  await loader.read(0, 1);
  for (const offset of [5000, 12000, 99800]) {
    loader.request(offset + 50, offset + 62);
    loader.request(offset + 50, offset + 62);
    expect(await loader.read(offset + 50, offset + 52)).toEqual([offset + 50, offset + 51]);
  }
  expect(loader.total).toBe(100000);
  expect(loader.metadata).toBe(100000);
  expect(loader.get(0)).toBeUndefined();
  loader.request(12050, 12060);
  expect(await loader.read(12050, 12051)).toEqual([12050]);
  expect(query.mock.calls.flat()).toEqual([0, 5000, 12000, 99800]);
  loader.stop();
});

it('keeps at most two viewport requests outstanding and prioritizes the latest jump', async () => {
  const complete = new Map<number, (value: ReturnType<typeof rows>) => void>();
  const query = vi.fn(
    (offset: number) =>
      new Promise<ReturnType<typeof rows>>((resolve) => complete.set(offset, resolve)),
  );
  const loader = new RangeLoader<number, number>(200);
  loader.reset(query, 0);
  await Promise.resolve();
  complete.get(0)?.(rows(0));
  await vi.waitFor(() => expect(loader.total).toBe(100000));
  loader.request(5010, 5020);
  loader.request(10010, 10020);
  loader.request(20010, 20020);
  loader.request(30010, 30020);
  await Promise.resolve();
  expect(query.mock.calls.flat()).toEqual([0, 5000, 10000]);
  complete.get(5000)?.(rows(5000));
  await vi.waitFor(() => expect(complete.has(30000)).toBe(true));
  complete.get(10000)?.(rows(10000));
  complete.get(30000)?.(rows(30000));
  await vi.waitFor(() => expect(loader.get(30010)).toBe(30010));
  expect(query.mock.calls.flat()).toEqual([0, 5000, 10000, 30000]);
  loader.stop();
});

it('discards old generations and retries failed visible requests after shrinking', async () => {
  const loader = new RangeLoader<number, number>(200);
  let finish!: (page: ReturnType<typeof rows>) => void;
  loader.reset(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
    0,
  );
  await Promise.resolve();
  const next = vi.fn(async (offset: number) => {
    if (offset === 200 && next.mock.calls.length === 2) throw new Error('temporary');
    return rows(offset, 211);
  });
  loader.reset(next, 2000);
  finish(rows(0));
  await vi.waitFor(() => expect(loader.error).toContain('temporary'));
  expect(loader.total).toBe(211);
  expect(loader.get(0)).toBeUndefined();
  loader.retry();
  await vi.waitFor(() => expect(loader.get(210)).toBe(210));
  expect(next.mock.calls.flat()).toEqual([2000, 200, 200]);
  loader.stop();
});

it('reads explicitly selected offscreen rows in order and refreshes an empty dataset', async () => {
  const loader = new RangeLoader<number, number>(200);
  loader.reset(async (offset) => rows(offset, 0), 0);
  await vi.waitFor(() => expect(loader.total).toBe(0));
  loader.reset(async (offset) => rows(offset));
  await vi.waitFor(() => expect(loader.total).toBe(100000));
  expect(await loader.read(399, 403)).toEqual([399, 400, 401, 402]);
  loader.stop();
});

it('stops fetching an explicit range after its reader is cancelled', async () => {
  const loader = new RangeLoader<number>(200);
  const abort = new AbortController();
  let finish!: () => void;
  const query = vi.fn(async (offset: number) => {
    if (offset === 200) await new Promise<void>((resolve) => (finish = resolve));
    return rows(offset);
  });
  loader.reset(query, 0);
  await loader.read(0, 1);
  const pending = loader.read(0, 10_000, abort.signal);
  await vi.waitFor(() => expect(finish).toBeDefined());
  abort.abort();
  finish();
  expect(await pending).toBeUndefined();
  expect(query.mock.calls.flat()).toEqual([0, 200]);
  loader.stop();
});

it('continues loading if the user scrolls away from a failed range', async () => {
  const loader = new RangeLoader<number>(200);
  const query = vi.fn(async (offset: number) => {
    if (offset === 5000) throw new Error('temporary');
    return rows(offset);
  });
  loader.reset(query, 0);
  await loader.read(0, 1);
  loader.request(5070, 5080);
  await vi.waitFor(() => expect(loader.error).toContain('temporary'));
  loader.request(10070, 10080);
  await vi.waitFor(() => expect(loader.get(10070)).toBe(10070));
  expect(loader.error).toBe('');
  expect(query.mock.calls.flat()).toEqual([0, 5000, 10000]);
  loader.stop();
});

it('retains every visible page even when the viewport exceeds the cache budget', async () => {
  const loader = new RangeLoader<number>(200, 2);
  const query = vi.fn(async (offset: number) => {
    if (query.mock.calls.length > 3) throw new Error('Duplicate visible request');
    return rows(offset);
  });
  loader.reset(query, 0);
  loader.request(0, 450);
  await vi.waitFor(() => expect(loader.get(449)).toBe(449));
  expect([loader.get(0), loader.get(200)]).toEqual([0, 200]);
  expect(query.mock.calls.flat()).toEqual([0, 200, 400]);
  loader.request(400, 450);
  expect(loader.get(0)).toBeUndefined();
  loader.stop();
});

it('keeps visible rows mounted across refreshes while explicit reads await fresh data', async () => {
  const loader = new RangeLoader<number>(200);
  loader.reset(async (offset) => rows(offset), 200);
  await loader.read(200, 201);
  let finish!: (page: ReturnType<typeof rows>) => void;
  loader.reset(() => new Promise((resolve) => (finish = resolve)));
  expect(loader.get(200)).toBe(200);
  await Promise.resolve();
  loader.reset(async () => ({ items: [999], total: 201 }));
  expect(loader.get(200)).toBe(200);
  expect(await loader.read(200, 201)).toEqual([999]);
  finish(rows(200));
  expect(loader.get(200)).toBe(999);
  expect(loader.get(201)).toBeUndefined();
  loader.reset(async () => rows(200), 200);
  expect(loader.get(200)).toBeUndefined();
  loader.stop();
});

it('publishes adjacent visible pages together when a deletion shifts their row IDs', async () => {
  const loader = new RangeLoader<number>(2);
  loader.reset(async (offset) => ({ items: [offset, offset + 1], total: 8 }), 0);
  loader.request(1, 3);
  await loader.read(1, 3);
  let finish!: () => void;
  loader.reset(async (offset) => {
    if (offset === 2) await new Promise<void>((resolve) => (finish = resolve));
    return { items: [offset + 1, offset + 2], total: 7 };
  });
  expect(await loader.read(1, 2)).toEqual([2]);
  expect([loader.get(1), loader.get(2)]).toEqual([1, 2]);
  finish();
  await loader.read(2, 3);
  expect([loader.get(1), loader.get(2)]).toEqual([2, 3]);
  loader.stop();
});
