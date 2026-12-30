import { afterEach, expect, it, vi } from 'vitest';
import { releaseListener, subscribeWithRetry } from './subscribe-with-retry';

afterEach(() => {
  vi.useRealTimers();
});

it('backs off repeated failures, reports once and stops retrying on disposal', async () => {
  vi.useFakeTimers();
  const subscribe = vi.fn().mockRejectedValue(new Error('Not connected'));
  const onError = vi.fn();
  const stop = subscribeWithRetry(subscribe, { onError });
  await vi.advanceTimersByTimeAsync(2999);
  expect(subscribe).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(1);
  expect(subscribe).toHaveBeenCalledTimes(3);
  expect(onError).toHaveBeenCalledOnce();
  stop();
  await vi.advanceTimersByTimeAsync(60_000);
  expect(subscribe).toHaveBeenCalledTimes(3);
});

it('releases an in-flight registration once and skips initialization after disposal', async () => {
  const pending = Promise.withResolvers<() => void>();
  const onReady = vi.fn();
  const release = vi.fn();
  const stop = subscribeWithRetry(() => pending.promise, { onReady, onError: vi.fn() });
  stop();
  pending.resolve(release);
  await pending.promise;
  stop();
  expect(onReady).not.toHaveBeenCalled();
  expect(release).toHaveBeenCalledOnce();
});

it('reports asynchronous listener cleanup failures', async () => {
  const error = new Error('Disconnected');
  const report = vi.fn();
  await releaseListener(() => Promise.reject(error), report);
  expect(report).toHaveBeenCalledWith(error);
});
