import { beforeEach, expect, it } from 'vitest';
import {
  changedPlaybackChunks,
  readPlaybackCheckpoint,
  savePlaybackCheckpoint,
  selectPlaybackCheckpoint,
  type PlaybackCheckpoint,
} from './playback-session';
import { persistedTrack } from '$lib/services/persisted-track';
import { trackTitle } from '$lib/services/track-titles';
import type { Track } from '$lib/types/music';

const track = {
  id: 'old-id',
  youtubeId: 'abcdefghijk',
  source: 'youtube' as const,
  title: 'Song',
  rawTitle: 'Music Source Title',
  musicMetadata: true,
  duration: 60,
  artist: 'Artist',
};
beforeEach(() => localStorage.clear());

it('finds only changed durable chunks and treats duplicate tracks as separate occurrences', () => {
  const before: Track[] = Array.from({ length: 410 }, (_, index) => ({
    ...track,
    queueEntryId: `entry-${index}`,
  }));
  const after = [...before];
  after[0] = { ...before[0], title: 'Updated' };
  after[120] = { ...before[120], title: 'Also updated' };
  after[201] = { ...before[201], filePath: 'private.opus' };
  after[409] = { ...before[409], title: 'Another changed chunk' };
  expect(changedPlaybackChunks(before, after)).toEqual([0, 2]);
  expect(
    changedPlaybackChunks(
      before,
      before.map((entry) => ({ ...entry })),
    ),
  ).toEqual([]);
  expect(changedPlaybackChunks(before, [...before].reverse())).toBeNull();
  expect(changedPlaybackChunks(before, after.slice(1))).toBeNull();
  after[300] = { ...before[300], youtubeId: 'lmnopqrstuv' };
  expect(changedPlaybackChunks(before, after)).toBeNull();
  expect(changedPlaybackChunks([track], [track])).toBeNull();
});

it('recovers the IndexedDB checkpoint when a metadata commit superseded localStorage', () => {
  const old: PlaybackCheckpoint = {
    currentTrack: track,
    currentTime: 23,
    volume: 35,
    isShuffled: false,
    repeatMode: 'off',
    history: [],
    wasPlaying: false,
    queueRevision: 'queue',
  };
  const edited = { ...track, title: 'Edited' };
  const committed = { ...old, currentTrack: edited, metadataRevision: 'new' };
  const snapshot = {
    tracks: [edited],
    revision: 'queue',
    metadataRevision: 'new',
    checkpoint: committed,
  };
  expect(selectPlaybackCheckpoint(snapshot, old)).toBe(committed);
  const latest = { ...committed, currentTime: 29 };
  expect(selectPlaybackCheckpoint(snapshot, latest)).toBe(latest);
});

it('retains occurrence identity without turning it into the source identity', () => {
  expect(persistedTrack({ ...track, youtubeId: [track.youtubeId] })).toBeNull();
  expect(persistedTrack({ ...track, queueEntryId: 'entry-second' })).toMatchObject({
    id: 'youtube:abcdefghijk',
    queueEntryId: 'entry-second',
  });
  expect(persistedTrack({ ...track, queueEntryId: '../../invalid' })).not.toHaveProperty(
    'queueEntryId',
  );
});

it('stores canonical display metadata without paths, proxy URLs or foreign audio', () => {
  const sanitized = persistedTrack({
    ...track,
    filePath: 'C:/private/hash.opus',
    coverUrl: 'http://127.0.0.1:1234/private-token',
    url: 'https://signed.googlevideo.com/token',
    albumArtist: 'Legacy artist',
    genre: 'Rock',
    year: 2020,
    trackNumber: 3,
    discNumber: 1,
  });
  expect(sanitized).toEqual({ ...track, id: 'youtube:abcdefghijk' });
  expect(persistedTrack({ ...track, source: 'local' })).toBeNull();
  expect(persistedTrack({ ...track, youtubeId: '../../x' })).toBeNull();
  expect(persistedTrack({ ...track, duration: Infinity })?.duration).toBe(0);
});

it.each([
  'https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg',
  'https://lh3.googleusercontent.com/artwork=w544-h544',
  'https://yt3.googleusercontent.com/artwork',
  'https://yt3.ggpht.com/artwork',
])('keeps artwork from %s across playback sessions', (coverUrl) => {
  expect(persistedTrack({ ...track, coverUrl })?.coverUrl).toBe(coverUrl);
});

it.each([
  'http://lh3.googleusercontent.com/artwork',
  'https://lh3.googleusercontent.com.example.com/artwork',
  'https://notgoogleusercontent.com/artwork',
  'https://user:secret@yt3.googleusercontent.com/artwork',
  'data:image/png;base64,cover',
])('does not persist artwork from %s', (coverUrl) => {
  expect(persistedTrack({ ...track, coverUrl })?.coverUrl).toBeUndefined();
});

it('recovers from missing, corrupted and partially invalid checkpoints', () => {
  expect(readPlaybackCheckpoint()).toBeNull();
  localStorage.setItem('resonance.v1.playback', '{bad');
  expect(readPlaybackCheckpoint()).toBeNull();
  localStorage.setItem(
    'resonance.v1.playback',
    JSON.stringify({
      currentTrack: { source: 'local' },
      volume: 500,
      currentTime: -10,
      repeatMode: 'invalid',
      history: [null, track],
    }),
  );
  expect(readPlaybackCheckpoint()).toMatchObject({
    currentTrack: null,
    volume: 100,
    currentTime: 0,
    isShuffled: false,
    repeatMode: 'off',
    history: [{ id: 'youtube:abcdefghijk' }],
  });
});

it.each(['', 'bad id', 'x'.repeat(129), 'bad/queue', 12])(
  'discards an invalid playback event queue identity %s without losing the track',
  (queueId) => {
    localStorage.setItem('resonance.v1.playback', JSON.stringify({ queueId, currentTrack: track }));
    expect(readPlaybackCheckpoint()).toMatchObject({
      queueId: undefined,
      currentTrack: { youtubeId: track.youtubeId },
    });
  },
);

it('retains a valid legacy queue identity', () => {
  const queueId = 'A_9-'.repeat(32);
  localStorage.setItem('resonance.v1.playback', JSON.stringify({ queueId }));
  expect(readPlaybackCheckpoint()?.queueId).toBe(queueId);
});

it('restores the preferred display title without persisting the AI proposal', () => {
  const saved = persistedTrack({
    ...track,
    metadata: {
      titles: [{ textLanguage: 'French', name: 'Chanson' }, null],
      contextDescription: 'Not needed for playback',
    },
  });
  expect(saved).not.toHaveProperty('metadata');
  expect(saved?.sessionTitles).toHaveLength(1);
  const restored = persistedTrack(saved);
  expect(trackTitle(restored!, 'french', 'english')).toBe('Chanson');
});

it('retains playback settings and bounds previous-track history', () => {
  savePlaybackCheckpoint({
    currentTrack: track,
    currentTime: 23,
    volume: 35,
    isShuffled: true,
    repeatMode: 'one',
    wasPlaying: true,
    history: Array.from({ length: 120 }, () => track),
  });
  expect(readPlaybackCheckpoint()).toMatchObject({
    currentTime: 23,
    volume: 35,
    isShuffled: true,
    repeatMode: 'one',
    wasPlaying: true,
  });
  expect(readPlaybackCheckpoint()?.history).toHaveLength(100);
});

it('drops untrusted legacy artists and never stores uploader fields in sessions', () => {
  const result = persistedTrack({
    ...track,
    rawTitle: undefined,
    musicMetadata: undefined,
    artist: 'Uploader Name',
    uploader: 'Uploader Name',
  });
  expect(result?.artist).toBeUndefined();
  expect(result).not.toHaveProperty('uploader');
  expect(persistedTrack({ ...track, title: 'Edited Title' })).toMatchObject({
    title: 'Edited Title',
    rawTitle: 'Music Source Title',
    musicMetadata: true,
    artist: 'Artist',
  });
});

it('pairs playback settings with the same durable revision and still accepts legacy snapshots', () => {
  const checkpoint: PlaybackCheckpoint = {
    currentTrack: track,
    currentTime: 18,
    volume: 50,
    isShuffled: false,
    repeatMode: 'off',
    history: [],
    wasPlaying: false,
  };
  const saved = { ...checkpoint, queueRevision: 'saved' };
  const snapshot = { tracks: [track], revision: 'saved', checkpoint: saved };
  const newestPosition = { ...saved, currentTime: 29 };
  expect(selectPlaybackCheckpoint(snapshot, newestPosition)).toEqual(newestPosition);
  expect(
    selectPlaybackCheckpoint(snapshot, { ...newestPosition, queueRevision: 'interrupted' }),
  ).toEqual(saved);
  expect(selectPlaybackCheckpoint({ ...snapshot, checkpoint: null }, checkpoint)).toEqual(
    checkpoint,
  );
});

it('recovers legacy queue chunks paused without a compatible position', () => {
  const snapshot = { tracks: [track], revision: 'saved', checkpoint: null };
  const unrelated: PlaybackCheckpoint = {
    currentTrack: track,
    currentTime: 27,
    volume: 100,
    isShuffled: true,
    repeatMode: 'one',
    history: [track],
    wasPlaying: true,
    queueRevision: 'different',
    queueEmpty: true,
  };
  for (const latest of [null, unrelated]) {
    expect(selectPlaybackCheckpoint(snapshot, latest)).toMatchObject({
      currentTrack: null,
      currentTime: 0,
      history: [],
      wasPlaying: false,
      queueEmpty: false,
    });
  }
});
