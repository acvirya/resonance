import { beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { downloadDir } from '@tauri-apps/api/path';
import { migrateTrack, migrateLibrary } from './library';
import { playlists } from '$lib/stores/playlists.svelte';
vi.mock('./library-snapshots', () => ({ readFolderSnapshots: vi.fn(async () => new Map()) }));
vi.mock('@tauri-apps/api/path', () => ({ downloadDir: vi.fn(async () => '/downloads') }));
const track = {
  id: 'old',
  title: 'Song',
  source: 'local' as const,
  duration: 1,
  filePath: '/downloads/abcdefghijk.mp3',
};
beforeEach(() => {
  localStorage.clear();
  playlists.items = [];
  vi.mocked(invoke).mockReset();
  vi.mocked(downloadDir).mockReset().mockResolvedValue('/downloads');
});
it('imports exact downloader filenames only from known old download folders', () => {
  expect(migrateTrack(track)).toBeNull();
  expect(migrateTrack(track, ['/downloads'])).toMatchObject({
    id: 'youtube:abcdefghijk',
    youtubeId: 'abcdefghijk',
    source: 'youtube',
  });
  expect(migrateTrack({ ...track, filePath: '/music/abcdefghijk.mp3' }, ['/downloads'])).toBeNull();
  expect(migrateTrack({ ...track, youtubeId: 'abcdefghijk' })).not.toBeNull();
  expect(migrateTrack({ ...track, youtubeId: '../escape' })).toBeNull();
});
it('preserves favorites and playlists, keeps v1 backup, and commits migration marker last', async () => {
  const remote = {
    ...track,
    source: 'youtube',
    id: 'youtube:abcdefghijk',
    youtubeId: 'abcdefghijk',
    filePath: undefined,
  };
  localStorage.setItem('resonance.v1.online-favorites', JSON.stringify([remote]));
  localStorage.setItem('resonance.v1.favorites', JSON.stringify([remote.id]));
  localStorage.setItem(
    'resonance.v1.playlists',
    JSON.stringify([{ id: 'mix', name: 'Mix', tracks: [remote, track] }]),
  );
  vi.mocked(invoke).mockResolvedValue(undefined);
  await migrateLibrary();
  expect(invoke).toHaveBeenCalledWith('library_import', {
    tracks: [expect.objectContaining({ library: true, favorite: true })],
  });
  expect(invoke).toHaveBeenCalledWith('library_migrate_playlist', {
    playlist: expect.objectContaining({ id: 'mix', tracks: expect.any(Array) }),
    offset: 0,
  });
  expect(vi.mocked(invoke).mock.calls.at(-1)).toEqual(['library_migration', { complete: true }]);
  expect(localStorage.getItem('resonance.v1.favorites')).not.toBeNull();
});
it('does not mark a partial migration complete and skips replay after success', async () => {
  localStorage.setItem(
    'resonance.v1.online-favorites',
    JSON.stringify([{ ...track, source: 'youtube', youtubeId: 'abcdefghijk' }]),
  );
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'library_import') throw 'disk full';
    return false;
  });
  await expect(migrateLibrary()).rejects.toBe('disk full');
  expect(invoke).not.toHaveBeenCalledWith('library_migration', { complete: true });
  vi.mocked(invoke).mockReset().mockResolvedValue(true);
  await migrateLibrary();
  expect(invoke).toHaveBeenCalledTimes(1);
});

it('preserves an online favorite whose legacy track only stores its ID in the primary key', async () => {
  const remote = { id: 'youtube:abcdefghijk', title: 'Song', source: 'youtube', duration: 1 };
  localStorage.setItem('resonance.v1.online-favorites', JSON.stringify([remote]));
  localStorage.setItem('resonance.v1.recent', JSON.stringify([track]));
  vi.mocked(invoke).mockResolvedValue(false);
  await migrateLibrary();
  expect(invoke).toHaveBeenCalledWith('library_import', {
    tracks: [
      expect.objectContaining({
        track: expect.objectContaining({ youtubeId: 'abcdefghijk' }),
        library: true,
        favorite: true,
      }),
    ],
  });
});

it('imports online tracks when the system download directory is unavailable', async () => {
  const remote = { id: 'youtube:abcdefghijk', title: 'Song', source: 'youtube', duration: 1 };
  localStorage.setItem('resonance.v1.online-favorites', JSON.stringify([remote]));
  vi.mocked(downloadDir).mockRejectedValue(new Error('Downloads unavailable'));
  vi.mocked(invoke).mockResolvedValue(false);

  await migrateLibrary();

  expect(downloadDir).not.toHaveBeenCalled();
  expect(invoke).toHaveBeenCalledWith('library_migration', { complete: true });
});

it('uses the system download directory when the legacy preference is malformed', async () => {
  localStorage.setItem('resonance.v1.preferences', JSON.stringify({ downloadFolder: 1 }));
  localStorage.setItem('resonance.v1.recent', JSON.stringify([track]));
  vi.mocked(invoke).mockResolvedValue(false);

  await migrateLibrary();

  expect(invoke).toHaveBeenCalledWith('library_migrate_asset', {
    track: expect.objectContaining({ youtubeId: 'abcdefghijk', filePath: track.filePath }),
  });
});

it('retries legacy reads before committing the migration marker', async () => {
  const key = 'resonance.v1.playlists';
  vi.mocked(invoke).mockResolvedValue(false);
  localStorage.setItem(key, '{broken');
  await expect(migrateLibrary()).rejects.toThrow();
  expect(invoke).not.toHaveBeenCalledWith('library_migration', { complete: true });
  expect(localStorage.getItem(key)).toBe('{broken');

  localStorage.setItem(key, '[]');
  const get = vi.spyOn(Storage.prototype, 'getItem').mockImplementationOnce(() => {
    throw new Error('Storage unavailable');
  });
  try {
    await expect(migrateLibrary()).rejects.toThrow('Storage unavailable');
    expect(invoke).not.toHaveBeenCalledWith('library_migration', { complete: true });
  } finally {
    get.mockRestore();
  }
  await migrateLibrary();
  expect(invoke).toHaveBeenCalledWith('library_migration', { complete: true });
});
