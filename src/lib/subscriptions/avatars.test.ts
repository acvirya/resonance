import { invoke } from '@tauri-apps/api/core';
import { listen, type Event } from '@tauri-apps/api/event';
import { expect, it, vi } from 'vitest';
import { watchAvatar } from './avatars';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));

it('reads visible artists once, refreshes only the changed one and drops obsolete results', async () => {
  const old = Promise.withResolvers<string>();
  const removed = Promise.withResolvers<string>();
  const release = vi.fn();
  vi.mocked(listen).mockResolvedValue(release);
  vi.mocked(invoke).mockReturnValueOnce(old.promise)
    .mockResolvedValueOnce('second').mockResolvedValueOnce('updated').mockReturnValueOnce(removed.promise);
  const first = vi.fn();
  const second = vi.fn();
  const stopFirst = watchAvatar('A', first);
  const stopSecond = watchAvatar('B', second);
  try {
    await vi.waitFor(() => expect(second).toHaveBeenCalledWith('second'));
    expect(listen).toHaveBeenCalledOnce();
    expect(invoke).toHaveBeenCalledTimes(2);
    const notify = (payload: string) => vi.mocked(listen).mock.calls[0][1]({ payload } as Event<string>);
    notify('A');
    await vi.waitFor(() => expect(first).toHaveBeenCalledWith('updated'));
    old.resolve('outdated');
    await old.promise;
    expect(first).toHaveBeenCalledOnce();
    expect(second).toHaveBeenCalledOnce();
    notify('B');
  } finally {
    stopFirst();
    stopSecond();
  }
  removed.resolve('late');
  await removed.promise;
  expect(second).toHaveBeenCalledOnce();
  expect(release).toHaveBeenCalledOnce();
});
