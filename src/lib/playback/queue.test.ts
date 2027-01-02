import { beforeEach, expect, it, vi } from 'vitest';
vi.mock('./player.svelte', () => ({
  player: {
    setOnTrackEnd: vi.fn(),
    setOnTrackFailure: vi.fn(),
    playbackSample: vi.fn(),
    loadTrack: vi.fn().mockResolvedValue(true),
    stop: vi.fn(),
    cancelPendingLoad: vi.fn(),
    cancelPendingResume: vi.fn(() => false),
    pause: vi.fn(),
    seek: vi.fn().mockResolvedValue(true),
    isFinished: false,
    isPlaying: true,
    error: null as string | null,
    currentTime: 0,
    isLoaded: vi.fn().mockReturnValue(true),
    togglePlay: vi.fn(),
    restoreVolume: vi.fn(),
    restorePosition: vi.fn(),
  },
}));
import { QueueStore } from './queue.svelte';
import { RadioQueue } from './radio-queue.svelte';
import { player } from './player.svelte';
import { invoke } from '@tauri-apps/api/core';
import type { Track } from '$lib/types/music';
import { connectivity } from '$lib/stores/connectivity.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
import { playlists } from '$lib/stores/playlists.svelte';
import { undo } from '$lib/stores/undo.svelte';
import { EventHistory, type HistoryEvent } from '$lib/events/history';
import { PlaybackEvents } from './playback-events';
const tracks = ['a', 'b', 'c'].map((id) => ({
  id,
  title: id,
  source: 'youtube' as const,
  youtubeId: id.repeat(11),
  duration: 5,
  filePath: `/${id}`,
}));

function mockRecommendationAvailability(availableAudio?: (string | undefined)[]) {
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'recommendation_filter_candidates' && args && 'ids' in args) return args.ids;
    if (command === 'available_audio_ids') return availableAudio;
  });
}

beforeEach(() => {
  undo.entries = [];
  connectivity.online = true;
  toasts.clear();
  vi.mocked(invoke).mockReset();
  mockRecommendationAvailability();
  vi.mocked(player.loadTrack).mockResolvedValue(true);
  vi.mocked(player.playbackSample).mockImplementation(() => ({ position: player.currentTime, playedMs: 0 }));
  Reflect.set(player, 'isFinished', false);
  Reflect.set(player, 'isPlaying', true);
  Reflect.set(player, 'currentTime', 0);
  Reflect.set(player, 'error', null);
});

it('drops a pending play when just the selected occurrence is removed', async () => {
  const queue = new QueueStore();
  queue.setQueue([tracks[0], tracks[1], tracks[1]]);
  const [current, selected, duplicate] = queue.queue;
  await queue.playTrack(current);
  vi.mocked(player.loadTrack).mockClear();
  const pending = queue.playTrack(selected);
  queue.removeQueueEntries([selected.queueEntryId!]);
  expect(await pending).toBe(false);
  expect(await queue.playTrack(selected)).toBe(false);
  expect(player.loadTrack).not.toHaveBeenCalled();
  expect(queue.currentTrack).toEqual(current);
  expect(queue.queue).toEqual([current, duplicate]);
});

it('resolves refreshed queue metadata when a pending play starts', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  const pending = queue.playTrack(queue.queue[0]);
  queue.refreshTracks((track) => ({ ...track, title: 'Updated' }));
  expect(await pending).toBe(true);
  expect(queue.currentTrack?.title).toBe('Updated');
  expect(vi.mocked(player.loadTrack).mock.lastCall?.[0]).toMatchObject({ title: 'Updated' });
});

it('interrupts a pending resume before waiting for Next in the navigation queue', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(queue.queue[0]);
  const resume = Promise.withResolvers<boolean>();
  vi.mocked(player.togglePlay).mockReturnValueOnce(resume.promise);
  const toggling = queue.togglePlay();
  await Promise.resolve();
  vi.mocked(player.cancelPendingResume).mockImplementationOnce(() => {
    resume.resolve(false);
    return true;
  });
  const next = queue.playNext();
  expect(await toggling).toBe(false);
  expect(await next).toBe(true);
  expect(queue.currentTrack?.id).toBe(tracks[1].id);
});

it('groups queue edits and transitions while keeping duplicate song occurrences distinct', async () => {
  const recorded: HistoryEvent[] = [];
  const history = new EventHistory(async (batch) => {
    for (const event of batch) recorded.push({ ...event, sequence: recorded.length + 1, schemaVersion: 1 });
  });
  const queue = new QueueStore(new RadioQueue(), new PlaybackEvents(history));
  queue.setQueue([tracks[0], tracks[0], tracks[1]]);
  const [first, second, third] = queue.queue;
  const queueId = queue.queueId;
  await queue.playTrack(first);
  await queue.playNext();
  queue.moveTrack(2, 0);
  queue.removeQueueEntries([third.queueEntryId!]);
  queue.cycleRepeat();
  queue.toggleShuffle();
  queue.clearQueue();
  await history.flush();

  const adds = recorded.filter((event) => event.eventType === 'queue_add');
  expect(adds.map((event) => event.payload.queueEntryId)).toEqual([first, second, third].map((track) => track.queueEntryId));
  expect(new Set(adds.map((event) => event.actionId)).size).toBe(1);
  const skip = recorded.find((event) => event.eventType === 'playback_skip')!;
  const transition = recorded.filter((event) => event.actionId === skip.actionId);
  expect(transition.map((event) => event.eventType)).toEqual(['playback_skip', 'playback_end', 'playback_start']);
  expect(transition.map((event) => event.payload.queueEntryId)).toEqual([first.queueEntryId, first.queueEntryId, second.queueEntryId]);
  expect(recorded.filter((event) => event.eventType.startsWith('queue_')).slice(3).map((event) => event.payload)).toEqual([
    { queueId, youtubeId: third.youtubeId, queueEntryId: third.queueEntryId, fromIndex: 2, toIndex: 0 },
    { queueId, youtubeId: third.youtubeId, queueEntryId: third.queueEntryId, previousIndex: 0 },
    { queueId, fromMode: 'off', toMode: 'all' },
    { queueId, fromEnabled: false, toEnabled: true },
    { queueId, reason: 'cleared' },
  ]);
  expect(recorded.at(-1)?.actionId).toBe(recorded.at(-2)?.actionId);
});

it.each(['clear', 'remove'])('restores offline suggestions after undoing %s of the last entry', async (operation) => {
  const fetchLocal = vi.fn().mockResolvedValue({ tracks: [tracks[2]], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline');
  const queue = new QueueStore(radio);
  await queue.playTrackSolo(tracks[0]);
  await radio.waitForNext();
  expect(radio.suggestions).toEqual([tracks[2]]);

  if (operation === 'clear') queue.clearQueue();
  else queue.removeFromQueue(queue.queue[0].queueEntryId!);
  expect(radio.seedId).toBeNull();
  await undo.undo();
  expect(radio.seedId).toBe(tracks[0].youtubeId);
  expect(radio.suggestions).toEqual([tracks[2]]);
  expect(fetchLocal).toHaveBeenCalledOnce();
});

it('consumes local suggestions through the queue only at the end, with manual play still available', async () => {
  const fetchLocal = vi.fn().mockResolvedValue({ tracks: [tracks[2]], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline');
  const queue = new QueueStore(radio);
  queue.setQueue(tracks.slice(0, 2));
  await queue.playTrack(queue.queue[0]);
  await radio.waitForNext();
  Reflect.set(player, 'isFinished', true);
  await queue.playNext(true, 'youtube:' + tracks[0].youtubeId);
  expect(queue.currentTrack?.id).toBe('b');
  expect(radio.suggestions).toEqual([tracks[2]]);
  queue.repeatMode = 'one';
  await queue.playNext(true, 'youtube:' + tracks[1].youtubeId);
  expect(queue.currentTrack?.id).toBe('b');
  expect(radio.suggestions).toEqual([tracks[2]]);
  expect(await queue.playRadioTrack(tracks[2])).toBe(true);
  expect(queue.currentTrack?.id).toBe('c');
  expect(queue.queue.map((track) => track.id)).toEqual(['a', 'b', 'c']);
  expect(radio.suggestions).toEqual([]);
});

it('drops ineligible local suggestions before either manual selection or autoplay', async () => {
  const [seed, stale, eligible] = tracks;
  const fetchLocal = vi.fn().mockResolvedValue({ tracks: [stale, eligible], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline');
  const queue = new QueueStore(radio);
  await queue.playTrackSolo(seed);
  await radio.waitForNext();
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === 'recommendation_filter_candidates' ? [eligible.youtubeId] : undefined,
  );

  expect(await queue.playRadioTrack(stale)).toBe(false);
  expect(queue.queue.map((track) => track.id)).toEqual([seed.id]);
  expect(radio.suggestions).toEqual([eligible]);

  vi.mocked(invoke).mockImplementation(async (command) =>
    command === 'recommendation_filter_candidates' ? [] : undefined,
  );
  expect(await queue.playNext()).toBe(false);
  expect(queue.queue.map((track) => track.id)).toEqual([seed.id]);
  expect(radio.reason).toBe('noCandidates');
});

it('keeps a manually selected suggestion out of Playing Tracks when its audio is unavailable offline', async () => {
  const [seed, suggestion] = tracks;
  const radio = new RadioQueue(vi.fn(), vi.fn().mockResolvedValue({ tracks: [suggestion], reason: null }));
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline');
  const queue = new QueueStore(radio);
  await queue.playTrackSolo(seed);
  await radio.waitForNext();
  connectivity.online = false;
  mockRecommendationAvailability([seed.youtubeId]);

  expect(await queue.playRadioTrack(suggestion)).toBe(false);
  expect(queue.queue.map((track) => track.id)).toEqual([seed.id]);
  expect(radio.suggestions).toEqual([suggestion]);

  mockRecommendationAvailability([seed.youtubeId, suggestion.youtubeId]);
  expect(await queue.playRadioTrack(suggestion)).toBe(true);
  expect(queue.currentTrack?.id).toBe(suggestion.id);
});

it('seeds local suggestions and records listening only when a paused load starts playing', async () => {
  const fetchLocal = vi.fn().mockResolvedValue({ tracks: [tracks[2]], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  const sink = vi.fn().mockResolvedValue(undefined);
  const history = new EventHistory(sink);
  const queue = new QueueStore(radio, new PlaybackEvents(history));
  Reflect.set(player, 'isPlaying', false);
  vi.mocked(player.togglePlay).mockResolvedValueOnce(true);

  expect(await queue.playTrackSolo(tracks[0])).toBe(true);
  queue.setRecommendationMode('offline');
  await history.flush();
  expect(fetchLocal).not.toHaveBeenCalled();
  expect(sink.mock.calls.flatMap(([batch]) => batch).map((event) => event.eventType)).toEqual(['queue_add']);

  expect(await queue.togglePlay()).toBe(true);
  await radio.waitForNext();
  await history.flush();
  expect(fetchLocal.mock.calls.map(([seed]) => seed)).toEqual([tracks[0].youtubeId]);
  expect(sink.mock.calls.flatMap(([batch]) => batch).map((event) => event.eventType)).toEqual(['queue_add', 'playback_start']);
});
it('removes selected occurrences together and undoes them in one step', async () => {
  const queue = new QueueStore();
  queue.setQueue([tracks[0], tracks[0], tracks[1], tracks[2]]);
  const [first, current, next, last] = queue.queue;
  await queue.playTrack(current);
  queue.removeQueueEntries([current.queueEntryId!, next.queueEntryId!]);
  await vi.waitFor(() => expect(queue.currentTrack?.queueEntryId).toBe(last.queueEntryId));
  expect(queue.queue.map((track) => track.queueEntryId)).toEqual([first.queueEntryId, last.queueEntryId]);
  expect(undo.entries).toHaveLength(1);
  await undo.undo();
  expect(queue.queue.map((track) => track.queueEntryId)).toEqual([first, current, next, last].map((track) => track.queueEntryId));
});

it('undoes duplicate removal, clear and reorder with stable IDs, while play/next are excluded', async () => {
  const queue = new QueueStore();
  queue.setQueue([tracks[0], tracks[0], tracks[1]]);
  const entries = queue.queue;
  await queue.playTrack(entries[1]);
  await queue.playNext();
  expect(undo.entries).toHaveLength(0);
  queue.moveTrack(0, 3);
  await undo.undo();
  expect(queue.queue.map((t) => t.queueEntryId)).toEqual(entries.map((t) => t.queueEntryId));
  queue.removeFromQueue(entries[0].queueEntryId!);
  await undo.undo();
  expect(queue.queue).toHaveLength(3);
  expect(queue.currentTrack?.queueEntryId).toBe(entries[2].queueEntryId);
  queue.clearQueue();
  await undo.undo();
  expect(queue.queue.map((t) => t.queueEntryId)).toEqual(entries.map((t) => t.queueEntryId));
  expect(queue.currentTrack?.queueEntryId).toBe(entries[2].queueEntryId);
  expect(player.restorePosition).toHaveBeenCalled();
});

it.each(['solo', 'playlist', 'clear', 'next'])('ignores a playlist snapshot superseded by %s', async (choice) => {
  const queue = new QueueStore();
  queue.setQueue(tracks.slice(0, 2));
  await queue.playTrack(queue.queue[0]);
  const delayed = Promise.withResolvers<Track[]>();
  vi.spyOn(playlists, 'allTracks').mockReturnValueOnce(delayed.promise).mockResolvedValueOnce([tracks[1]]);
  const pending = queue.playPlaylist('old');
  if (choice === 'solo') await queue.playTrackSolo(tracks[1]);
  if (choice === 'playlist') await queue.playPlaylist('new');
  if (choice === 'clear') queue.clearQueue();
  if (choice === 'next') await queue.playNext();
  const current = queue.queue;
  delayed.resolve([tracks[2]]);
  await pending;
  expect(queue.queue).toBe(current);
  expect(queue.currentTrack?.id).toBe(choice === 'clear' ? undefined : 'b');
});

it('keeps a playlist request when the current track ends automatically', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks.slice(0, 2));
  await queue.playTrack(queue.queue[0]);
  const delayed = Promise.withResolvers<Track[]>();
  vi.spyOn(playlists, 'allTracks').mockReturnValueOnce(delayed.promise);
  const pending = queue.playPlaylist('requested');
  Reflect.set(player, 'isFinished', true);
  await queue.playNext(true, 'youtube:' + tracks[0].youtubeId);
  expect(queue.currentTrack?.id).toBe('b');
  delayed.resolve([tracks[2]]);
  await pending;
  expect(queue.currentTrack?.id).toBe('c');
});

it('discards only obsolete queue edits when playback switches to another playlist', async () => {
  const queue = new QueueStore();
  queue.setQueue([tracks[0]]);
  await queue.playTrack(queue.queue[0]);
  const unrelated = vi.fn();
  undo.record('Change preference', unrelated);
  queue.queueLast(tracks[1]);
  expect(undo.latest?.label).toBe('Queue last');

  await queue.playAll([tracks[2]]);
  expect(queue.sessionHistory).toEqual([]);
  await undo.undo();
  expect(unrelated).toHaveBeenCalledOnce();
  expect(queue.queue.map(({ id }) => id)).toEqual(['c']);
});

it('keeps the first addition to an empty queue undoable', async () => {
  const queue = new QueueStore();
  queue.queueLast(tracks[0]);
  await vi.waitFor(() => expect(queue.currentTrack?.id).toBe('a'));
  await undo.undo();
  expect(queue.queue).toEqual([]);
  expect(queue.currentTrack).toBeNull();
});

it('skips online-only successors when the active track is removed offline', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(queue.queue[0]);
  const [current, , last] = queue.queue;
  connectivity.online = false;
  mockRecommendationAvailability([last.youtubeId]);
  vi.mocked(player.loadTrack).mockClear();

  queue.removeFromQueue(current.queueEntryId!);
  await vi.waitFor(() => expect(queue.isNavigating).toBe(false));
  expect(queue.currentTrack).toBe(last);
  expect(player.loadTrack).toHaveBeenCalledTimes(1);
});

it('stops the removed current track even when the next source cannot start', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks.slice(0, 2));
  await queue.playTrack(queue.queue[0]);
  vi.mocked(player.stop).mockClear();
  vi.mocked(player.loadTrack).mockResolvedValueOnce(false);

  queue.removeFromQueue(queue.queue[0].queueEntryId!);
  expect(queue.currentTrack).toBeNull();
  await vi.waitFor(() => expect(queue.isNavigating).toBe(false));
  expect(player.stop).toHaveBeenCalledOnce();
  expect(queue.currentTrack).toBeNull();
  expect(queue.queue.map((track) => track.id)).toEqual(['b']);
});
it.each(['next', 'last'] as const)('preserves an idle queue when adding songs %s after a failed start', async (position) => {
  const queue = new QueueStore();
  Reflect.set(player, 'error', 'Private video');
  vi.mocked(player.loadTrack).mockResolvedValueOnce(false);
  expect(await queue.playAll(tracks.slice(0, 2))).toBe(false);
  const original = queue.queue;
  if (position === 'next') queue.queueNext(tracks[2]);
  else queue.queueLast(tracks[2]);
  expect(queue.queue.map(({ id }) => id)).toEqual(position === 'next' ? ['c', 'a', 'b'] : ['a', 'b', 'c']);
  queue.queueMany([tracks[2], tracks[1]], position);
  expect(queue.queue.map(({ id }) => id)).toEqual(
    position === 'next' ? ['c', 'b', 'c', 'a', 'b'] : ['a', 'b', 'c', 'c', 'b'],
  );
  expect(queue.queue).toEqual(expect.arrayContaining(original));
  expect(queue.currentTrack).toBeNull();
  expect(player.loadTrack).toHaveBeenCalledOnce();
});

it('keeps the first song and subsequent insertions while the first audio load is pending', async () => {
  const queue = new QueueStore();
  let finish!: (success: boolean) => void;
  vi.mocked(player.loadTrack).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const playing = queue.playTrackSolo(tracks[0]);
  queue.queueLast(tracks[2]);
  await vi.waitFor(() => expect(finish).toBeDefined());
  queue.queueNext(tracks[1]);
  queue.queueMany([tracks[1]], 'last');
  finish(true);
  expect(await playing).toBe(true);
  expect(queue.currentTrack?.id).toBe('a');
  expect(queue.queue.map((track) => track.id)).toEqual(['a', 'b', 'c', 'b']);
});

it('offers retry/skip and excludes permanent failures even across repeated queue cycles', async () => {
  const queue = new QueueStore();
  queue.setQueue([tracks[0], tracks[1], tracks[1], tracks[2]]);
  await queue.playTrack(queue.queue[0]);
  Reflect.set(player, 'error', 'Private video');
  vi.mocked(player.loadTrack).mockResolvedValueOnce(false);
  expect(await queue.playTrack(queue.queue[1])).toBe(false);
  expect(player.pause).toHaveBeenCalled();
  expect(toasts.items.at(-1)?.actions?.map((action) => action.label)).toEqual(['Retry', 'Skip']);
  Reflect.set(player, 'error', null);
  await toasts.items
    .at(-1)
    ?.actions?.find((action) => action.label === 'Skip')
    ?.run();
  expect(queue.currentTrack?.id).toBe('c');
  queue.repeatMode = 'queue';
  await queue.playNext();
  expect(queue.currentTrack?.id).toBe('a');
  await queue.playNext();
  expect(queue.currentTrack?.id).toBe('c');
});
it.each(['remove', 'clear', 'replace', 'play'] as const)('retires failure actions after %s', async (change) => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(queue.queue[0]);
  Reflect.set(player, 'error', 'Private video');
  vi.mocked(player.loadTrack).mockResolvedValueOnce(false);
  await queue.playTrack(queue.queue[1]);
  const notice = toasts.items.at(-1)!;
  expect(notice.actions).toHaveLength(2);
  Reflect.set(player, 'error', null);
  if (change === 'remove') queue.removeFromQueue(1);
  if (change === 'clear') queue.clearQueue();
  if (change === 'replace') await queue.playTrackSolo(tracks[2]);
  if (change === 'play') await queue.playTrack(queue.queue[2]);
  vi.mocked(player.loadTrack).mockClear();
  for (const action of notice.actions!) await action.run();
  expect(player.loadTrack).not.toHaveBeenCalled();
  expect(toasts.items).not.toContain(notice);
});

it('binds identical replacement errors to the most recent request', async () => {
  const queue = new QueueStore();
  await queue.playTrackSolo(tracks[0]);
  Reflect.set(player, 'error', 'Private video');
  vi.mocked(player.loadTrack).mockResolvedValueOnce(false).mockResolvedValueOnce(false);
  await queue.playTrackSolo(tracks[1]);
  await queue.playTrackSolo({ ...tracks[2], title: tracks[1].title });
  expect(toasts.items).toHaveLength(1);
  await toasts.items[0].actions![0].run();
  expect(queue.currentTrack?.id).toBe('c');
});

it('skips a paid track during queue navigation without requesting its metadata', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(queue.queue[0]);
  Reflect.set(player, 'error', 'PaidContentException');
  vi.mocked(player.loadTrack).mockResolvedValueOnce(false);
  expect(await queue.playNext()).toBe(true);
  expect(queue.currentTrack?.id).toBe('c');
  expect(invoke).not.toHaveBeenCalledWith('online_metadata', { youtubeId: tracks[1].youtubeId });
});

it('navigates, removes and reorders duplicate occurrences by entry identity', async () => {
  const queue = new QueueStore();
  queue.setQueue([tracks[0], tracks[0], tracks[1]]);
  const [first, second, last] = queue.queue;
  expect(new Set(queue.queue.map((track) => track.queueEntryId)).size).toBe(3);
  await queue.playTrack(first);
  expect(queue.peekNext()?.queueEntryId).toBe(second.queueEntryId);
  await queue.playNext();
  expect(queue.currentTrack?.queueEntryId).toBe(second.queueEntryId);
  queue.removeFromQueue(first.queueEntryId!);
  expect(queue.currentTrack?.queueEntryId).toBe(second.queueEntryId);
  queue.moveTrack(0, 2);
  expect(queue.queue.map((track) => track.queueEntryId)).toEqual([
    last.queueEntryId,
    second.queueEntryId,
  ]);
  await queue.playPrevious();
  expect(queue.currentTrack?.queueEntryId).toBe(last.queueEntryId);
});

it.each(['off', 'one', 'queue'] as const)('mirrors Next at the queue boundary with repeat %s', async (repeat) => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  queue.repeatMode = repeat;
  await queue.playTrack(queue.queue[0]);
  Reflect.set(player, 'currentTime', 42);
  expect(await queue.playPrevious()).toBe(repeat !== 'off');
  expect(queue.currentTrack?.queueEntryId).toBe(queue.queue.at(repeat === 'off' ? 0 : -1)?.queueEntryId);
  expect(player.seek).not.toHaveBeenCalled();
});

it('preserves repeated visits in shuffle history and rejects IDs reused by another song', async () => {
  const queue = new QueueStore();
  const [a, b, c] = tracks.map((track) => ({ ...track, queueEntryId: track.id }));
  queue.restoreSession([a, b, c], {
    currentTrack: c,
    currentTime: 0,
    volume: 80,
    isShuffled: true,
    repeatMode: 'off',
    history: [a, b, a, { ...a, queueEntryId: b.queueEntryId }],
    wasPlaying: false,
  });
  for (const expected of [a, b, a]) {
    expect(await queue.playPrevious()).toBe(true);
    expect(queue.currentTrack?.queueEntryId).toBe(expected.queueEntryId);
  }
  expect(await queue.playPrevious()).toBe(false);
});

it('walks back through active shuffle history and queues the departed entry for Next', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  const [a, b, c] = queue.queue;
  await queue.playTrack(a);
  await queue.playTrack(b);
  await queue.playTrack(c);
  queue.toggleShuffle();
  queue.removeFromQueue(b.queueEntryId!);
  expect(await queue.playPrevious()).toBe(true);
  expect(queue.currentTrack?.queueEntryId).toBe(a.queueEntryId);
  expect(await queue.playPrevious()).toBe(false);
  expect(await queue.playNext()).toBe(true);
  expect(queue.currentTrack?.queueEntryId).toBe(c.queueEntryId);
});

it('preserves the active duplicate and all entry IDs across session restore and metadata refresh', async () => {
  const original = new QueueStore();
  original.setQueue([tracks[0], tracks[0]]);
  const second = original.queue[1];
  const restored = new QueueStore();
  restored.restoreSession(original.queue, {
    currentTrack: { ...second, title: 'Hydrated title', downloaded: true },
    currentTime: 2,
    volume: 80,
    isShuffled: false,
    repeatMode: 'off',
    history: [],
    wasPlaying: false,
  });
  expect(restored.currentTrack?.queueEntryId).toBe(second.queueEntryId);
  expect(restored.currentTrack).toBe(restored.queue[1]);
  expect(restored.queue.map((item) => [item.title, item.downloaded])).toEqual([
    ['Hydrated title', true],
    ['Hydrated title', true],
  ]);
  vi.mocked(invoke).mockResolvedValue({ ...tracks[0], title: 'Fresh title' });
  await restored.playTrack(second);
  await vi.waitFor(() => expect(restored.currentTrack?.title).toBe('Fresh title'));
  expect(restored.queue.map((track) => track.queueEntryId)).toEqual(
    original.queue.map((track) => track.queueEntryId),
  );
  expect(restored.currentTrack?.queueEntryId).toBe(second.queueEntryId);
});

it('refreshes catalogue metadata for every occurrence while keeping the active entry', () => {
  const queue = new QueueStore();
  queue.setQueue([tracks[0], tracks[0], tracks[1]]);
  const entries = queue.queue;
  queue.currentTrack = entries[1];

  queue.refreshTracks((track) => track);
  expect(queue.queue).toBe(entries);
  queue.refreshTracks((track) =>
    track.id === 'a' ? { ...tracks[0], title: 'Edited', downloaded: true } : track,
  );

  expect(queue.queue.map((track) => track.queueEntryId)).toEqual(
    entries.map((track) => track.queueEntryId),
  );
  expect(queue.queue.map((track) => track.title)).toEqual(['Edited', 'Edited', 'b']);
  expect(queue.queue[2]).toBe(entries[2]);
  expect(queue.currentTrack).toBe(queue.queue[1]);
});

it('uses refreshed metadata for previous tracks and already drawn shuffle choices', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(tracks[0]);
  await queue.playNext();
  queue.toggleShuffle();
  const next = queue.peekNext()!;
  const previous = queue.sessionHistory[0];
  queue.refreshTracks((track) => ({ ...track, title: 'Updated ' + track.id }));
  expect(queue.peekNext()).toMatchObject({ queueEntryId: next.queueEntryId, title: 'Updated ' + next.id });
  await queue.playPrevious();
  expect(player.loadTrack).toHaveBeenLastCalledWith(
    expect.objectContaining({ queueEntryId: previous.queueEntryId, title: 'Updated ' + previous.id }), 0,
    expect.any(Function), false,
  );
});

it('skips unavailable sources offline, avoids metadata requests, and stops an empty offline queue', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(tracks[0]);
  connectivity.online = false;
  vi.mocked(invoke).mockResolvedValue([tracks[0].youtubeId, tracks[2].youtubeId]);
  vi.mocked(player.loadTrack).mockClear();
  expect(await queue.playNext()).toBe(true);
  expect(queue.currentTrack?.id).toBe('c');
  expect(player.loadTrack).toHaveBeenCalledExactlyOnceWith(expect.objectContaining(tracks[2]), 0, expect.any(Function), false);
  expect(
    toasts.items.some(
      (toast) => toast.message === 'Offline mode skipped tracks without saved audio.',
    ),
  ).toBe(true);
  expect(invoke).toHaveBeenCalledWith('available_audio_ids', {
    ids: tracks.map((track) => track.youtubeId),
  });
  expect(
    vi.mocked(invoke).mock.calls.filter(([command]) => command === 'online_metadata'),
  ).toHaveLength(1);
  vi.mocked(invoke).mockResolvedValue([]);
  queue.cycleRepeat();
  queue.cycleRepeat();
  Reflect.set(player, 'isFinished', true);
  expect(await queue.playNext(true, `youtube:${tracks[2].youtubeId}`)).toBe(false);
  expect(player.pause).toHaveBeenCalled();
  connectivity.online = true;
});
it('keeps playback in place and surfaces a failed offline lookup so navigation can be retried', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(tracks[0]);
  connectivity.online = false;
  vi.mocked(invoke).mockRejectedValueOnce('Catalogue busy');
  vi.mocked(player.pause).mockClear();
  expect(await queue.playNext()).toBe(false);
  expect(queue.currentTrack?.id).toBe('a');
  expect(player.pause).not.toHaveBeenCalled();
  expect(toasts.items.map((item) => item.message)).toContain('Could not check offline audio: Catalogue busy');
  vi.mocked(invoke).mockResolvedValue(tracks.map((track) => track.youtubeId));
  expect(await queue.playNext()).toBe(true);
  expect(queue.currentTrack?.id).toBe('b');
});

it('looks up only deduplicated queue and selected sources in bounded offline batches', async () => {
  const queue = new QueueStore();
  const playlist = Array.from({ length: 201 }, (_, i) => {
    const youtubeId = String(i).padStart(11, '0');
    return { ...tracks[0], id: `youtube:${youtubeId}`, youtubeId };
  });
  const last = playlist[200];
  connectivity.online = false;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    const ids = args && 'ids' in args ? (args.ids as string[]) : [];
    if (command === 'available_audio_ids' && ids.includes(last.youtubeId)) {
      return [last.youtubeId];
    }
    return [];
  });
  queue.playAll([...playlist, playlist[0]]);
  await vi.waitFor(() => expect(queue.currentTrack?.id).toBe(last.id));
  expect(
    vi.mocked(invoke).mock.calls.filter(([command]) => command === 'available_audio_ids'),
  ).toEqual([
    ['available_audio_ids', { ids: playlist.slice(0, 200).map((track) => track.youtubeId) }],
    ['available_audio_ids', { ids: [last.youtubeId] }],
    ['available_audio_ids', { ids: [last.youtubeId] }],
  ]);
});
it('does not load an offline candidate if the queue is cleared during the file check', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  connectivity.online = false;
  vi.mocked(player.loadTrack).mockClear();
  let release!: (ids: string[]) => void;
  vi.mocked(invoke).mockReturnValueOnce(
    new Promise((resolve) => {
      release = resolve;
    }),
  );
  const pending = queue.playTrack(tracks[0]);
  await vi.waitFor(() =>
    expect(invoke).toHaveBeenCalledWith('available_audio_ids', { ids: [tracks[0].youtubeId] }),
  );
  queue.clearQueue();
  release([tracks[0].youtubeId]);
  expect(await pending).toBe(false);
  expect(player.loadTrack).not.toHaveBeenCalled();
});
it('queues whole playlists after the current track or at the end without reversing order', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(tracks[0]);
  const additions = ['x', 'y'].map((id) => ({ ...tracks[0], id, youtubeId: id.repeat(11) }));
  queue.queueMany(additions, 'next');
  expect(queue.queue.map((t) => t.id)).toEqual(['a', 'x', 'y', 'b', 'c']);
  queue.queueMany(additions, 'last');
  expect(queue.queue.map((t) => t.id)).toEqual(['a', 'x', 'y', 'b', 'c', 'x', 'y']);
});
it('starts an offline playlist from an available track and does not loop when none exist', async () => {
  const queue = new QueueStore();
  connectivity.online = false;
  vi.mocked(invoke).mockResolvedValue([tracks[2].youtubeId]);
  queue.playAll(tracks);
  await vi.waitFor(() => expect(queue.currentTrack?.id).toBe('c'));
  expect(player.loadTrack).toHaveBeenLastCalledWith(expect.objectContaining(tracks[2]), 0, expect.any(Function), false);
  expect(queue.queue).toMatchObject(tracks);
  vi.mocked(invoke).mockResolvedValue([]);
  vi.mocked(player.loadTrack).mockClear();
  vi.mocked(player.pause).mockClear();
  expect(await queue.playAll(tracks)).toBe(false);
  expect(player.pause).not.toHaveBeenCalled();
  expect(queue.currentTrack?.id).toBe('c');
  expect(player.loadTrack).not.toHaveBeenCalled();
});
it('retries an errored source at its last position but restarts a naturally finished track', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(tracks[0]);
  Reflect.set(player, 'isFinished', true);
  Reflect.set(player, 'currentTime', 3);
  Reflect.set(player, 'error', 'Connection stalled');
  await queue.togglePlay();
  expect(player.loadTrack).toHaveBeenLastCalledWith(expect.objectContaining(tracks[0]), 3, expect.any(Function), false);
  Reflect.set(player, 'error', null);
  await queue.togglePlay();
  expect(player.loadTrack).toHaveBeenLastCalledWith(expect.objectContaining(tracks[0]), 0, expect.any(Function), false);
});
it('peeks the actual next shuffle choice without consuming it and follows repeat modes', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(tracks[0]);
  expect(queue.peekNext()?.id).toBe('b');
  queue.toggleShuffle();
  const next = queue.peekNext();
  expect(queue.peekNext()).toEqual(next);
  await queue.playNext();
  expect(queue.currentTrack?.id).toBe(next?.id);
  queue.cycleRepeat();
  queue.cycleRepeat();
  expect(queue.peekNext()?.id).toBe(queue.currentTrack?.id);
  queue.toggleShuffle();
  queue.cycleRepeat();
  await queue.playTrack(tracks[2]);
  expect(queue.peekNext()).toBeNull();
  queue.cycleRepeat();
  expect(queue.peekNext()?.id).toBe('a');
});
it('starts playlist playback from the first track or a random track when shuffle is active', async () => {
  const queue = new QueueStore();
  queue.playAll(tracks);
  await vi.waitFor(() => expect(queue.currentTrack?.id).toBe('a'));
  queue.toggleShuffle();
  const random = vi.spyOn(Math, 'random').mockReturnValue(0.9);
  queue.playAll(tracks);
  await vi.waitFor(() => expect(queue.currentTrack?.id).toBe('c'));
  expect(queue.queue).toMatchObject(tracks);
  random.mockRestore();
});

it('plays while Music metadata is pending and ignores stale metadata after navigation', async () => {
  const queue = new QueueStore(new RadioQueue(async () => ({ tracks: [], continuation: null })));
  const remote: Track = {
    id: 'youtube:abcdefghijk',
    youtubeId: 'abcdefghijk',
    title: 'Search title',
    source: 'youtube',
    duration: 0,
  };
  let finish!: (track: Track) => void;
  vi.mocked(invoke).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  expect(await queue.playTrackSolo(remote)).toBe(true);
  expect(queue.currentTrack?.title).toBe('Search title');
  finish({ ...remote, title: 'Music title', album: 'Music album' });
  await vi.waitFor(() => expect(queue.currentTrack?.album).toBe('Music album'));
  expect(queue.queue[0].title).toBe('Music title');
  vi.mocked(invoke).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  await queue.playTrackSolo(remote);
  await queue.playTrackSolo(tracks[0]);
  finish({ ...remote, title: 'Stale Music title' });
  await Promise.resolve();
  expect(queue.currentTrack?.id).toBe('a');
});

it('keeps a catalogue edit to the playing occurrence when earlier metadata arrives', async () => {
  const queue = new QueueStore(new RadioQueue(async () => ({ tracks: [], continuation: null })));
  let finish!: (value: Track) => void;
  vi.mocked(invoke).mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
  await queue.playTrackSolo(tracks[0]);
  queue.refreshTracks((item) => ({ ...item, title: 'Edited title' }));
  finish({ ...tracks[0], title: 'Old title' });
  await Promise.resolve();
  await Promise.resolve();
  expect(queue.currentTrack?.title).toBe('Edited title');
  expect(queue.queue[0]).toBe(queue.currentTrack);
});

it('rejects metadata for a different recording', async () => {
  const queue = new QueueStore();
  const remote: Track = {
    id: 'youtube:abcdefghijk',
    youtubeId: 'abcdefghijk',
    title: 'Original',
    source: 'youtube',
    duration: 0,
  };
  vi.mocked(invoke).mockResolvedValue({
    ...remote,
    youtubeId: 'different__',
    title: 'Wrong recording',
  });
  await queue.playTrackSolo(remote);
  await Promise.resolve();
  expect(queue.currentTrack?.title).toBe('Original');
});

it('commits navigation only after a successful load and supports history', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(tracks[0]);
  vi.mocked(player.loadTrack).mockResolvedValueOnce(false);
  expect(await queue.playNext()).toBe(false);
  expect(queue.currentTrack?.id).toBe('a');
  await queue.playNext();
  expect(queue.currentTrack?.id).toBe('b');
  await queue.playPrevious();
  expect(queue.currentTrack?.id).toBe('a');
});

it.each(['track', 'playlist'] as const)('keeps the active queue when a replacement %s fails', async (kind) => {
  const queue = new QueueStore();
  queue.setQueue(tracks.slice(0, 2));
  await queue.playTrack(queue.queue[0]);
  queue.queueLast(tracks[1]);
  const original = queue.queue;
  const queueId = queue.queueId;
  let finish!: (value: boolean) => void;
  vi.mocked(player.loadTrack).mockImplementationOnce(
    () => new Promise((resolve) => { finish = resolve; }),
  );
  const pending = kind === 'track' ? queue.playTrackSolo(tracks[2]) : queue.playAll([tracks[2]]);
  await vi.waitFor(() => expect(queue.loadingTrack?.id).toBe('c'));
  expect(queue.queue).toBe(original);
  expect(queue.currentTrack).toBe(original[0]);
  Reflect.set(player, 'error', 'Private video');
  finish(false);
  expect(await pending).toBe(false);
  expect(queue.queue).toBe(original);
  expect(queue.queueId).toBe(queueId);
  expect(undo.latest?.label).toBe('Queue last');
  expect(queue.currentTrack).toBe(original[0]);
  expect(player.stop).not.toHaveBeenCalled();
  expect(player.pause).not.toHaveBeenCalled();
  expect(toasts.items.at(-1)?.actions?.map(({ label }) => label)).toEqual(['Retry']);
  const retry = toasts.items.at(-1)?.actions?.find(({ label }) => label === 'Retry');
  expect(retry).toBeDefined();
  await retry?.run();
  expect(queue.queue.map(({ id }) => id)).toEqual(['c']);
  expect(queue.currentTrack).toBe(queue.queue[0]);
  expect(queue.queueId).not.toBe(queueId);
  expect(undo.latest).toBeUndefined();
});

it.each([
  [true, 'b'],
  [false, 'a'],
] as const)('applies queued additions to the active queue after a switch returns %s', async (loaded, active) => {
  const queue = new QueueStore();
  await queue.playTrackSolo(tracks[0]);
  const source = Promise.withResolvers<boolean>();
  vi.mocked(player.loadTrack).mockReturnValueOnce(source.promise);
  const switching = queue.playTrackSolo(tracks[1]);
  await vi.waitFor(() => expect(queue.loadingTrack?.id).toBe('b'));

  queue.queueLast(tracks[1]);
  queue.queueMany([tracks[0]], 'last');
  queue.queueNext(tracks[2]);
  expect(queue.queue.map(({ id }) => id)).toEqual(['a']);

  source.resolve(loaded);
  expect(await switching).toBe(loaded);
  await vi.waitFor(() => expect(queue.isNavigating).toBe(false));
  expect(queue.currentTrack?.id).toBe(active);
  expect(queue.queue.map(({ id }) => id)).toEqual([active, 'c', 'b', 'a']);
});

it.each([
  [false, false], [false, true], [true, false], [true, true],
])('only promotes radio after the main queue finishes (shuffle %s, natural end %s)', async (shuffle, automatic) => {
  const recommended = { ...tracks[2], queueEntryId: undefined };
  const radio = new RadioQueue(async () => ({ tracks: [recommended], continuation: null }));
  const queue = new QueueStore(radio);
  queue.setQueue(tracks.slice(0, 2));
  queue.isShuffled = shuffle;
  await queue.playTrack(queue.queue[0]);
  await vi.waitFor(() => expect(radio.suggestions).toEqual([recommended]));
  const [first, second] = queue.queue;
  Reflect.set(player, 'isFinished', automatic);

  expect(queue.peekNext()?.queueEntryId).toBe(second.queueEntryId);
  expect(await queue.playNext(automatic, `youtube:${first.youtubeId}`)).toBe(true);
  expect(queue.currentTrack?.queueEntryId).toBe(second.queueEntryId);
  expect(radio.suggestions).toEqual([recommended]);
  expect(queue.peekNext()).toEqual(recommended);
  expect(await queue.playNext(automatic, `youtube:${second.youtubeId}`)).toBe(true);
  expect(queue.queue.slice(0, 2)).toEqual([first, second]);
  expect(queue.currentTrack).toEqual(queue.queue[2]);
  expect(queue.currentTrack?.youtubeId).toBe(recommended.youtubeId);
  expect(queue.currentTrack?.queueEntryId).toBeTruthy();
  expect(radio.suggestions).toEqual([]);
  expect(undo.entries).toHaveLength(0);
});

it.each(['queue', 'one'] as const)('respects repeat %s but lets explicit radio selection play', async (repeat) => {
  const radio = new RadioQueue(async () => ({ tracks: tracks.slice(1), continuation: null }));
  const queue = new QueueStore(radio);
  await queue.playTrackSolo(tracks[0]);
  await vi.waitFor(() => expect(radio.suggestions).toEqual(tracks.slice(1)));
  queue.repeatMode = repeat;
  Reflect.set(player, 'isFinished', true);
  expect(await queue.playNext(true, `youtube:${tracks[0].youtubeId}`)).toBe(true);
  expect(queue.queue).toHaveLength(1);
  expect(radio.suggestions).toEqual(tracks.slice(1));
  expect(await queue.playNext()).toBe(true);
  expect(queue.queue).toHaveLength(1);
  expect(radio.suggestions).toEqual(tracks.slice(1));

  expect(await queue.playRadioTrack(tracks[2])).toBe(true);
  expect(queue.currentTrack?.youtubeId).toBe(tracks[2].youtubeId);
  expect(queue.queue.at(-1)?.queueEntryId).toBe(queue.currentTrack?.queueEntryId);
  expect(radio.suggestions).toEqual([tracks[1]]);
  expect(await queue.playRadioTrack(tracks[2])).toBe(false);
  expect(queue.queue).toHaveLength(2);
});

it('clearing the queue invalidates a pending end-of-track radio promotion', async () => {
  let finish!: (page: { tracks: Track[]; continuation: null }) => void;
  const radio = new RadioQueue(() => new Promise((resolve) => { finish = resolve; }));
  const queue = new QueueStore(radio);
  await queue.playTrackSolo(tracks[0]);
  Reflect.set(player, 'isFinished', true);
  const next = queue.playNext(true, `youtube:${tracks[0].youtubeId}`);
  await Promise.resolve();
  queue.clearQueue();
  finish({ tracks: [tracks[1]], continuation: null });
  expect(await next).toBe(false);
  expect(queue.queue).toEqual([]);
  expect(queue.currentTrack).toBeNull();
  expect(radio.suggestions).toEqual([]);
});

it.each(['radio', 'offline'] as const)('only promotes %s suggestions with saved audio when disconnected', async (mode) => {
  const fetchPage = vi.fn().mockResolvedValue({ tracks: tracks.slice(1), continuation: null });
  const fetchLocal = vi.fn().mockResolvedValue({ tracks: tracks.slice(1), reason: null });
  const radio = new RadioQueue(fetchPage, fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode(mode);
  const queue = new QueueStore(radio);
  await queue.playTrackSolo(tracks[0]);
  await vi.waitFor(() => expect(radio.suggestions).toHaveLength(2));
  connectivity.online = false;
  mockRecommendationAvailability([tracks[0].youtubeId, tracks[2].youtubeId]);
  Reflect.set(player, 'isFinished', true);

  expect(await queue.playNext(true, `youtube:${tracks[0].youtubeId}`)).toBe(true);
  expect(queue.currentTrack?.youtubeId).toBe(tracks[2].youtubeId);
  expect(radio.suggestions).toEqual([tracks[1]]);
  expect(mode === 'radio' ? fetchPage : fetchLocal).toHaveBeenCalledTimes(1);
});

it('wraps to a downloaded entry when the offline availability lookup fails', async () => {
  const queue = new QueueStore(new RadioQueue(vi.fn().mockResolvedValue({ tracks: [], continuation: null })));
  const saved = { ...tracks[0], id: 'saved', youtubeId: 'saved000000', downloaded: true };
  queue.setQueue([saved, tracks[1], tracks[2]]);
  await queue.playTrack(queue.queue[2]);
  queue.cycleRepeat();
  connectivity.online = false;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'available_audio_ids') throw new Error('Database temporarily unavailable');
  });
  Reflect.set(player, 'isFinished', true);

  expect(await queue.playNext(true, `youtube:${tracks[2].youtubeId}`)).toBe(true);
  expect(queue.currentTrack?.queueEntryId).toBe(queue.queue[0].queueEntryId);
  expect(player.loadTrack).toHaveBeenLastCalledWith(expect.objectContaining({ youtubeId: saved.youtubeId }), 0, expect.any(Function), true);
});

it.each([
  'unavailable offline', 'unplayable online', 'interrupted by disconnect',
])('continues a local batch when the last suggestion is %s', async (failure) => {
  const nextBatch = { ...tracks[2], id: 'd', title: 'd', youtubeId: 'ddddddddddd', filePath: '/d' };
  const fetchLocal = vi.fn()
    .mockResolvedValueOnce({ tracks: tracks.slice(1), reason: null })
    .mockResolvedValueOnce({ tracks: [nextBatch], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline');
  const queue = new QueueStore(radio);
  await queue.playTrackSolo(tracks[0]);
  await radio.waitForNext();
  expect(await queue.playNext()).toBe(true);
  expect(queue.currentTrack?.id).toBe('b');
  expect(radio.suggestions).toEqual([tracks[2]]);

  mockRecommendationAvailability([tracks[0].youtubeId, tracks[1].youtubeId, nextBatch.youtubeId]);
  if (failure === 'unavailable offline') connectivity.online = false;
  if (failure !== 'unavailable offline') vi.mocked(player.loadTrack).mockImplementationOnce(async () => {
    if (failure === 'interrupted by disconnect') connectivity.online = false;
    return false;
  });
  Reflect.set(player, 'isFinished', true);

  expect(await queue.playNext(true, `youtube:${tracks[1].youtubeId}`)).toBe(true);
  expect(queue.currentTrack?.id).toBe(nextBatch.id);
  expect(fetchLocal.mock.calls.map(([seed, , online]) => [seed, online])).toEqual([
    [tracks[0].youtubeId, true], [tracks[1].youtubeId, connectivity.online],
  ]);
});

it('honors Queue next during local recommendation validation', async () => {
  const radio = new RadioQueue(vi.fn(), async () => ({ tracks: [tracks[2]], reason: null }));
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline');
  const queue = new QueueStore(radio);
  await queue.playTrackSolo(tracks[0]);
  await radio.waitForNext();
  const check = Promise.withResolvers<boolean>();
  const validate = vi.spyOn(radio, 'revalidateLocalSuggestions').mockReturnValueOnce(check.promise);
  const next = queue.playNext();
  await vi.waitFor(() => expect(validate).toHaveBeenCalled());
  queue.queueNext(tracks[1]);
  check.resolve(true);
  expect(await next).toBe(true);
  expect(queue.currentTrack?.id).toBe(tracks[1].id);
  expect(radio.suggestions).toMatchObject([tracks[2]]);
});

it('refills an online-ranked batch with cached candidates after disconnection', async () => {
  const cached = { ...tracks[2], id: 'd', youtubeId: 'ddddddddddd' };
  const fetchLocal = vi.fn()
    .mockResolvedValueOnce({ tracks: tracks.slice(1), reason: null })
    .mockResolvedValueOnce({ tracks: [cached], reason: null });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline');
  const queue = new QueueStore(radio);
  await queue.playTrackSolo(tracks[0]);
  await radio.waitForNext();
  connectivity.online = false;
  mockRecommendationAvailability([tracks[0].youtubeId, cached.youtubeId]);

  expect(await queue.playNext()).toBe(true);
  expect(queue.currentTrack?.youtubeId).toBe(cached.youtubeId);
  expect(fetchLocal.mock.calls.map(([seed, , online]) => [seed, online])).toEqual([
    [tracks[0].youtubeId, true], [tracks[0].youtubeId, false],
  ]);
});

it('ends local autoplay when the offline refill finds no audio', async () => {
  const fetchLocal = vi.fn()
    .mockResolvedValueOnce({ tracks: tracks.slice(1), reason: null })
    .mockResolvedValueOnce({ tracks: [], reason: 'noOfflineAudio' });
  const radio = new RadioQueue(vi.fn(), fetchLocal);
  radio.configureOffline(true, 1, 1, 0.8);
  radio.setMode('offline');
  const queue = new QueueStore(radio);
  await queue.playTrackSolo(tracks[0]);
  await radio.waitForNext();
  connectivity.online = false;
  mockRecommendationAvailability([tracks[0].youtubeId]);

  expect(await queue.playNext()).toBe(false);
  expect(queue.currentTrack?.id).toBe('a');
  expect(radio.suggestions).toEqual([]);
  expect(radio.reason).toBe('noOfflineAudio');
  expect(await queue.playNext()).toBe(false);
  expect(fetchLocal).toHaveBeenCalledTimes(2);
});

it('stops automatic navigation at the end and honors repeat one', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(tracks[2]);
  Reflect.set(player, 'isFinished', true);
  expect(await queue.playNext(true, 'youtube:ccccccccccc')).toBe(false);
  queue.repeatMode = 'one';
  expect(await queue.playNext(true, 'youtube:ccccccccccc')).toBe(true);
  expect(queue.currentTrack?.id).toBe('c');
  expect(await queue.playNext(true, '/old')).toBe(false);
});

it.each(['off', 'one', 'queue'] as const)('advances past a failed automatic source with repeat %s', async (repeat) => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(queue.queue[0]);
  queue.repeatMode = repeat;
  Reflect.set(player, 'isFinished', true);
  vi.mocked(player.loadTrack).mockResolvedValueOnce(false);
  expect(await queue.playNext(true, 'youtube:aaaaaaaaaaa')).toBe(true);
  expect(queue.currentTrack?.id).toBe(repeat === 'one' ? 'b' : 'c');
});

it.each(['one', 'queue'] as const)('stops a cycle of late decoder failures with repeat %s', async (repeat) => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  queue.repeatMode = repeat;
  await queue.playTrack(queue.queue[0]);
  const fail = vi.mocked(player.setOnTrackFailure).mock.lastCall![0]!;
  vi.mocked(player.loadTrack).mockClear();
  vi.mocked(player.pause).mockClear();
  expect(await queue.playNext()).toBe(true);
  for (const id of ['b', 'c']) {
    expect(queue.currentTrack?.id).toBe(id);
    Reflect.set(player, 'error', 'The audio source is unavailable');
    Reflect.set(player, 'isFinished', true);
    fail(`youtube:${queue.currentTrack!.youtubeId}`);
    await vi.waitFor(() => expect(queue.currentTrack?.id).toBe(id === 'b' ? 'c' : 'a'));
    Reflect.set(player, 'error', null);
    Reflect.set(player, 'isFinished', false);
  }
  Reflect.set(player, 'error', 'The audio source is unavailable');
  fail('youtube:aaaaaaaaaaa');
  await vi.waitFor(() => expect(player.pause).toHaveBeenCalledOnce());
  expect(vi.mocked(player.loadTrack).mock.calls.map(([track]) => track.id)).toEqual(['b', 'c', 'a']);
  Reflect.set(player, 'error', null);
  expect(await queue.playTrack(queue.queue[1])).toBe(true);
});

it('wraps to a saved track when the last occurrence cannot be replayed in repeat one', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(queue.queue[2]);
  connectivity.online = false;
  mockRecommendationAvailability([tracks[0].youtubeId]);
  queue.repeatMode = 'one';
  Reflect.set(player, 'isFinished', true);
  expect(await queue.playNext(true, `youtube:${tracks[2].youtubeId}`)).toBe(true);
  expect(queue.currentTrack?.queueEntryId).toBe(queue.queue[0].queueEntryId);
});
it('does not replay tracks after a complete shuffle cycle', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  queue.toggleShuffle();
  await queue.playTrack(tracks[0]);
  Reflect.set(player, 'isFinished', true);
  const visited = new Set(['a']);
  for (let i = 0; i < 2; i++) {
    await queue.playNext(true, `youtube:${queue.currentTrack?.youtubeId}`);
    visited.add(queue.currentTrack!.id);
  }
  expect(visited.size).toBe(3);
  expect(await queue.playNext(true, `youtube:${queue.currentTrack?.youtubeId}`)).toBe(false);
});

it('does not restore an old track when the queue is cleared during a pending load', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  let finish!: (value: boolean) => void;
  vi.mocked(player.loadTrack).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const pending = queue.playTrack(tracks[0]);
  await vi.waitFor(() => expect(finish).toBeTypeOf('function'));
  queue.clearQueue();
  finish(true);
  expect(await pending).toBe(false);
  expect(queue.currentTrack).toBeNull();
  expect(queue.queue).toEqual([]);
  expect(player.stop).toHaveBeenCalled();
});

it('commits a pending Next when a different occurrence is removed', async () => {
  const queue = new QueueStore();
  queue.setQueue([tracks[0], tracks[1], tracks[1]]);
  await queue.playTrack(queue.queue[0]);
  const target = queue.queue[1];
  let finish!: (value: boolean) => void;
  vi.mocked(player.loadTrack).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const pending = queue.playNext();
  await vi.waitFor(() => expect(finish).toBeTypeOf('function'));
  queue.removeFromQueue(queue.queue[2].queueEntryId!);
  finish(true);
  expect(await pending).toBe(true);
  expect(queue.currentTrack?.queueEntryId).toBe(target.queueEntryId);
});

it('cancels a removed pending occurrence and advances to the following occurrence', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(queue.queue[0]);
  let finish!: (value: boolean) => void;
  vi.mocked(player.loadTrack).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const pending = queue.playNext();
  await vi.waitFor(() => expect(finish).toBeTypeOf('function'));
  vi.mocked(player.cancelPendingLoad).mockClear();
  vi.mocked(player.stop).mockClear();
  queue.removeFromQueue(queue.queue[1].queueEntryId!);
  expect(player.cancelPendingLoad).toHaveBeenCalledOnce();
  expect(player.stop).not.toHaveBeenCalled();
  finish(true);
  expect(await pending).toBe(false);
  await vi.waitFor(() => expect(queue.currentTrack?.id).toBe('c'));
});

it('keeps playing the current track when the final pending entry is removed', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks.slice(0, 2));
  await queue.playTrack(queue.queue[0]);
  const load = Promise.withResolvers<boolean>();
  vi.mocked(player.loadTrack).mockClear().mockReturnValueOnce(load.promise);
  vi.mocked(player.stop).mockClear();
  const pending = queue.playNext();
  await vi.waitFor(() => expect(queue.loadingTrack?.id).toBe('b'));

  queue.removeFromQueue(queue.queue[1].queueEntryId!);
  load.resolve(false);
  expect(await pending).toBe(false);
  expect(player.stop).not.toHaveBeenCalled();
  expect(player.loadTrack).toHaveBeenCalledOnce();
  expect(queue.currentTrack?.id).toBe('a');
});

it('cancels a resolving Next when undo restores queue data without changing the active entry', async () => {
  const queue = new QueueStore();
  queue.setQueue(tracks);
  await queue.playTrack(queue.queue[0]);
  queue.queueLast(tracks[0]);
  let finish!: (value: boolean) => void;
  vi.mocked(player.loadTrack).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  const pending = queue.playNext();
  await vi.waitFor(() => expect(finish).toBeTypeOf('function'));
  vi.mocked(player.stop).mockClear();
  await undo.undo();
  expect(player.stop).toHaveBeenCalledOnce();
  finish(true);
  expect(await pending).toBe(false);
  expect(queue.queue).toHaveLength(3);
  expect(queue.currentTrack?.id).toBe('a');
});

it('restores a paused session without playing and resumes from the saved position on Play', async () => {
  const queue = new QueueStore();
  expect(
    queue.restoreSession(tracks, {
      currentTrack: tracks[1],
      currentTime: 2,
      volume: 35,
      isShuffled: true,
      repeatMode: 'one',
      history: [tracks[0]],
      wasPlaying: false,
    }),
  ).toBe(true);
  expect(queue.currentTrack).toMatchObject(tracks[1]);
  expect(queue.sessionHistory).toMatchObject([tracks[0]]);
  expect(queue.isShuffled).toBe(true);
  expect(queue.repeatMode).toBe('one');
  expect(player.restorePosition).toHaveBeenCalledWith(2);
  expect(player.restoreVolume).toHaveBeenCalledWith(35);
  vi.mocked(player.isLoaded).mockReturnValueOnce(false);
  Reflect.set(player, 'currentTime', 2);
  await queue.togglePlay();
  expect(player.loadTrack).toHaveBeenLastCalledWith(expect.objectContaining(tracks[1]), 2, expect.any(Function), false);
});

it('does not overwrite a user action with a late session restoration', () => {
  const queue = new QueueStore();
  queue.clearQueue();
  expect(
    queue.restoreSession(tracks, {
      currentTrack: tracks[0],
      currentTime: 2,
      volume: 35,
      isShuffled: false,
      repeatMode: 'off',
      history: [],
      wasPlaying: false,
    }),
  ).toBe(false);
  expect(queue.queue).toEqual([]);
});

it('restores the queue without overwriting shuffle and repeat changed during startup', () => {
  const queue = new QueueStore();
  queue.toggleShuffle();
  queue.cycleRepeat();

  expect(queue.restoreSession(tracks, {
    currentTrack: tracks[0],
    currentTime: 0,
    volume: 35,
    isShuffled: false,
    repeatMode: 'one',
    history: [],
    wasPlaying: false,
  })).toBe(true);
  expect(queue.currentTrack).toMatchObject(tracks[0]);
  expect(queue.isShuffled).toBe(true);
  expect(queue.repeatMode).toBe('queue');
});

it('allows seeking a restored paused track before requesting a stream', async () => {
  const write = vi.fn().mockResolvedValue(undefined);
  const history = new EventHistory(write);
  const queue = new QueueStore(new RadioQueue(), new PlaybackEvents(history));
  queue.setQueue(tracks);
  await history.flush();
  write.mockClear();
  queue.currentTrack = tracks[0];
  vi.mocked(player.isLoaded).mockReturnValueOnce(false);
  expect(await queue.seek(3)).toBe(true);
  expect(player.restorePosition).toHaveBeenLastCalledWith(3);
  await history.flush();
  expect(write).not.toHaveBeenCalled();
});

it('does not resurrect an old snapshot after clearing the queue', () => {
  const queue = new QueueStore();
  queue.restoreSession(tracks, {
    currentTrack: null,
    currentTime: 0,
    volume: 80,
    isShuffled: false,
    repeatMode: 'off',
    history: [],
    wasPlaying: false,
    queueEmpty: true,
  });
  expect(queue.queue).toEqual([]);
  expect(queue.currentTrack).toBeNull();
});

it.each([true, false])('never redirects a restored entry ID to a different source (present=%s)', (present) => {
  const queue = new QueueStore();
  const other = { ...tracks[0], queueEntryId: 'reused' };
  const current = { ...tracks[1], queueEntryId: 'reused' };
  queue.restoreSession(present ? [other, current] : [other], {
    currentTrack: current,
    currentTime: 2,
    volume: 80,
    isShuffled: false,
    repeatMode: 'off',
    history: [],
    wasPlaying: false,
  });
  expect(queue.queue).toHaveLength(2);
  expect(queue.currentTrack).toBe(queue.queue[1]);
  expect(queue.currentTrack?.id).toBe(current.id);
  expect(queue.currentTrack?.queueEntryId).not.toBe('reused');
});
