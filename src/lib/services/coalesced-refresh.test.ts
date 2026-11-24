import { expect, it, vi } from 'vitest';
import { coalescedRefresh } from './coalesced-refresh';
it('coalesces overlapping invalidations, discards stale reads and publishes the trailing measurement', async () => {
  let resolve!: (n: number) => void;
  const read = vi
    .fn()
    .mockImplementationOnce(() => new Promise<number>((r) => (resolve = r)))
    .mockResolvedValue(2);
  const publish = vi.fn();
  const reader = coalescedRefresh(read, publish);
  const first = reader.refresh();
  expect(reader.refresh()).toBe(first);
  reader.refresh();
  resolve(1);
  await first;
  expect(read).toHaveBeenCalledTimes(2);
  expect(publish.mock.calls).toEqual([[2]]);
});
it('can retry failed readers and never publishes after disposal', async () => {
  const read = vi.fn().mockRejectedValueOnce(new Error('IO')).mockResolvedValue(3);
  const publish = vi.fn();
  const reader = coalescedRefresh(read, publish);
  await expect(reader.refresh()).rejects.toThrow('IO');
  await reader.refresh();
  expect(publish).toHaveBeenCalledWith(3);
  const pending = reader.refresh();
  reader.dispose();
  await pending;
  expect(publish).toHaveBeenCalledTimes(1);
});
it('does not lose an invalidation in the completion microtask', async () => {
  const read = vi.fn().mockResolvedValue(1);
  const reader = coalescedRefresh(read, vi.fn());
  const first = reader.refresh();
  await Promise.resolve();
  await reader.refresh();
  await first;
  expect(read).toHaveBeenCalledTimes(2);
});

it('runs a pending refresh after a superseded read fails', async () => {
  let fail!: (error: Error) => void;
  const read = vi
    .fn()
    .mockImplementationOnce(
      () =>
        new Promise((_ok, reject) => {
          fail = reject;
        }),
    )
    .mockResolvedValue(5);
  const publish = vi.fn();
  const reader = coalescedRefresh(read, publish);
  const first = reader.refresh();
  const next = reader.refresh();
  fail(new Error('temporary failure'));
  await Promise.all([first, next]);
  expect(publish.mock.calls).toEqual([[5]]);
});
