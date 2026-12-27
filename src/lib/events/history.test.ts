import { describe, expect, it, vi } from 'vitest';
import { EventHistory } from './history';

describe('event writer', () => {
  it('flushes a playback start recorded immediately after an empty flush', async () => {
    const write = vi.fn().mockResolvedValue(undefined);
    const history = new EventHistory(write);
    void history.flush();
    history.action('Play').record('playback_start', {});
    await history.flush();
    expect(write).toHaveBeenCalledWith([expect.objectContaining({ eventType: 'playback_start' })]);
  });

  it('retries an unacknowledged batch using its original IDs and action context', async () => {
    const write = vi
      .fn()
      .mockRejectedValueOnce(new Error('temporarily unavailable'))
      .mockResolvedValue(undefined);
    const history = new EventHistory(write);
    const action = history.action('Next track');
    action.record('playback_skip', { reason: 'offline_unavailable' }, 'automatic');
    await expect(history.flush()).rejects.toThrow('temporarily unavailable');
    action.record('playback_start', { trigger: 'next' });
    await history.flush();
    const [retried, next] = write.mock.calls[1][0];
    expect(retried).toEqual(write.mock.calls[0][0][0]);
    expect(retried.origin).toBe('automatic');
    expect(retried.actionOrigin).toBe('user');
    expect(next.actionId).toBe(retried.actionId);
    expect(next.eventId).not.toBe(retried.eventId);
  });

  it('flushes large actions in bounded batches preserving all event order', async () => {
    const write = vi.fn().mockResolvedValue(undefined);
    const history = new EventHistory(write);
    const action = history.action('Play playlist');
    for (let index = 0; index < 1025; index++) action.record('queue_add', { index });
    await history.flush();
    expect(write.mock.calls.map(([batch]) => batch.length)).toEqual([512, 512, 1]);
    expect(
      write.mock.calls.flatMap(([batch]) =>
        batch.map((event: { payload: { index: number } }) => event.payload.index),
      ),
    ).toEqual(Array.from({ length: 1025 }, (_, index) => index));
  });
});
