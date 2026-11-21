import { beforeEach, expect, it } from 'vitest';
import {
  readPlaybackCheckpoint,
  savePlaybackCheckpoint,
  selectPlaybackCheckpoint,
  sessionTrack,
  type PlaybackCheckpoint,
} from './playback-session';
import { trackTitle } from './track-titles';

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

it('retains occurrence identity without turning it into the source identity', () => {
  expect(sessionTrack({ ...track, queueEntryId: 'entry-second' })).toMatchObject({
    id: 'youtube:abcdefghijk',
    queueEntryId: 'entry-second',
  });
  expect(sessionTrack({ ...track, queueEntryId: '../../invalid' })).not.toHaveProperty(
    'queueEntryId',
  );
});

it('stores canonical display metadata without paths, proxy URLs or foreign audio', () => {
  const sanitized = sessionTrack({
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
  expect(sessionTrack({ ...track, source: 'local' })).toBeNull();
  expect(sessionTrack({ ...track, youtubeId: '../../x' })).toBeNull();
  expect(sessionTrack({ ...track, duration: Infinity })?.duration).toBe(0);
  expect(
    sessionTrack({ ...track, coverUrl: 'https://i.ytimg.com/vi/abcdefghijk/hqdefault.jpg' })
      ?.coverUrl,
  ).toContain('i.ytimg.com');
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

it('restores the preferred display title without persisting the AI proposal', () => {
  const saved = sessionTrack({
    ...track,
    metadata: {
      manual: { title: false },
      ai: {
        proposal: {
          fields: {
            titles: [{ textLanguage: 'French', name: 'Chanson' }, null],
            contextDescription: 'Not needed for playback',
          },
        },
      },
    },
  });
  expect(saved).not.toHaveProperty('metadata');
  expect(saved?.sessionTitles).toHaveLength(1);
  const restored = sessionTrack(saved);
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
  const result = sessionTrack({
    ...track,
    rawTitle: undefined,
    musicMetadata: undefined,
    artist: 'Uploader Name',
    uploader: 'Uploader Name',
  });
  expect(result?.artist).toBeUndefined();
  expect(result).not.toHaveProperty('uploader');
  expect(sessionTrack({ ...track, title: 'Edited Title' })).toMatchObject({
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
