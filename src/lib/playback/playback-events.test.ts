import { expect, it, vi } from 'vitest';
import type { Track } from '$lib/types/music';
import { EventHistory } from '$lib/events/history';
import { PlaybackEvents } from './playback-events';

const track = {
  id: 'song',
  youtubeId: 'abcdefghijk',
  title: 'Song',
  source: 'youtube',
  duration: 30,
  queueEntryId: 'occurrence-1',
} satisfies Track;

it('distinguishes occurrences, records skipped entries without sessions, and ends each listened session once', async () => {
  const write = vi.fn().mockResolvedValue(undefined);
  const history = new EventHistory(write);
  const playback = new PlaybackEvents(history);
  playback.start(
    history.action('Play track'),
    'queue-1',
    track,
    { position: 0, playedMs: 0 },
    'direct_play',
  );
  const action = history.action('Next track');
  const duplicate = { ...track, queueEntryId: 'occurrence-2' };
  playback.skip(action, 'queue-1', duplicate, 'offline_unavailable');
  playback.skip(action, 'queue-1', duplicate, 'source_unavailable');
  playback.skip(action, 'queue-1', track, 'manual_next', 13.4);
  playback.end(action, { position: 13.4, playedMs: 3400 }, 'skipped');
  playback.end(action, { position: 13.4, playedMs: 3400 }, 'skipped');
  playback.start(
    action,
    'queue-1',
    { ...track, queueEntryId: 'occurrence-3' },
    { position: 0, playedMs: 0 },
    'next',
  );
  await history.flush();
  const [start, unavailable, skipped, end, next] = write.mock.calls[0][0];
  expect(write.mock.calls[0][0]).toHaveLength(5);
  expect(unavailable.payload).toMatchObject({
    queueEntryId: 'occurrence-2',
    playbackSessionId: null,
    positionMs: null,
  });
  expect(skipped.payload.playbackSessionId).toBe(start.payload.playbackSessionId);
  expect(end.payload).toMatchObject({
    playbackSessionId: skipped.payload.playbackSessionId,
    playedMs: 3400,
    endPositionMs: 13400,
  });
  expect(next.actionId).toBe(end.actionId);
  expect(next.payload.playbackSessionId).not.toBe(end.payload.playbackSessionId);
});
