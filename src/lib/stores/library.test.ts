import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { library, LibraryStore } from './library.svelte';
import { CollectionStore } from './collection.svelte';
import { playlists } from './playlists.svelte';
import { toasts } from './toasts.svelte';
import { downloads as sharedDownloads, DownloadStore } from '$lib/downloads/downloads.svelte';
import { removeTrack } from '$lib/services/track-batch';
import { online } from './online.svelte';
const track = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube' as const,
  title: 'Song',
  duration: 10,
};
const changeId = '12345678-1234-1234-1234-123456789abc';
beforeEach(() => {
  vi.mocked(invoke).mockReset();
  playlists.items = [];
});
afterEach(() => {
  vi.restoreAllMocks();
  toasts.clear();
  online.results = [];
});
it('does not overwrite a catalogue mutation with a page that started before it', async () => {
  const collection = new CollectionStore();
  let finish!: (value: unknown) => void;
  vi.mocked(invoke).mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  collection.configure({ scope: 'library' }, 0);
  await vi.waitFor(() => expect(finish).toBeDefined());
  const edited = { ...track, title: 'New title', inLibrary: true, downloaded: true };
  library.applyTrack(edited);
  finish({ tracks: [track], total: 1 });
  await vi.waitFor(() => expect(collection.pending).toBe(false));
  expect(library.snapshot(collection.get(0)!)).toEqual(edited);
  collection.stop();
});
it('publishes every saved snapshot and updates recent tracks with a single revision', async () => {
  const store = new LibraryStore();
  const second = { ...track, id: 'youtube:other______', youtubeId: 'other______' };
  const saved = [
    { ...track, title: 'Saved title', inLibrary: true, downloaded: true },
    { ...second, inLibrary: true },
  ];
  store.recentTracks = [track];
  vi.mocked(invoke).mockResolvedValueOnce({ changeId, tracks: saved });
  await store.batch([track, second], 'add');
  expect(store.snapshot(track)).toEqual(saved[0]);
  expect(store.snapshot(second)).toEqual(saved[1]);
  expect(store.recentTracks).toEqual([saved[0]]);
  expect(store.revision).toBe(1);
});

it('uses the authoritative favorite result including automatic library membership', async () => {
  const store = new LibraryStore(new DownloadStore());
  vi.mocked(invoke).mockResolvedValue({ ...track, isFavorite: true, inLibrary: true });
  await store.action(track, 'favorite');
  expect(store.isFavorite(track)).toBe(true);
  expect(store.isInLibrary(track)).toBe(true);
  vi.mocked(invoke).mockResolvedValue({ ...track, isFavorite: true, inLibrary: true });
  await store.add(track);
  expect(store.isInLibrary(track)).toBe(true);
});
it('removes the managed download and clears favorites and playlist references', async () => {
  const store = library;
  vi.spyOn(sharedDownloads, 'withCancelledSources').mockImplementation((_, mutate) => mutate());
  const downloaded = {
    ...track,
    isFavorite: true,
    inLibrary: true,
    downloaded: true,
    filePath: '/private/hash.opus',
  };
  store.remember(downloaded);
  online.results = [downloaded];
  playlists.items = [{ id: 'mix', name: 'Mix', tracks: [downloaded] }];
  vi.mocked(invoke).mockResolvedValue({
    changeId,
    tracks: [{ ...track, inLibrary: false, isFavorite: false, downloaded: false }],
  });
  await removeTrack(downloaded, 'remove', store);
  expect(invoke).toHaveBeenCalledWith('track_batch', { tracks: [downloaded], action: 'remove' });
  expect(store.isInLibrary(downloaded)).toBe(false);
  expect(store.isFavorite(track)).toBe(false);
  expect(store.snapshot(track).filePath).toBeUndefined();
  expect(playlists.items[0].tracks).toEqual([]);
  expect(online.results[0].downloaded).toBe(false);
});
it('preserves membership and favorite state when removal fails', async () => {
  const store = new LibraryStore(new DownloadStore());
  const saved = { ...track, inLibrary: true, isFavorite: true };
  store.remember(saved);
  vi.mocked(invoke).mockRejectedValue('locked');
  expect(await removeTrack(track, 'remove', store)).toBe(false);
  expect(store.isInLibrary(track)).toBe(true);
  expect(store.isFavorite(track)).toBe(true);
});
it('rejects oversized catalogue selections before touching downloads or native state', async () => {
  const withCancelledSources = vi.fn();
  const store = new LibraryStore({ withCancelledSources });
  await expect(store.batch(Array(10_001).fill(track), 'remove')).rejects.toThrow('10,000');
  expect(withCancelledSources).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalled();
});
it('waits for a pending favorite before removing so it cannot restore deleted membership', async () => {
  const store = new LibraryStore(new DownloadStore());
  let finish!: (value: typeof track & { inLibrary: boolean; isFavorite: boolean }) => void;
  vi.mocked(invoke).mockImplementation((command) =>
    command === 'library_action'
      ? new Promise((resolve) => {
          finish = resolve;
        })
      : Promise.resolve({ changeId, tracks: [{ ...track, inLibrary: false, isFavorite: false }] }),
  );
  const favorite = store.action(track, 'favorite');
  await vi.waitFor(() => expect(finish).toBeDefined());
  const removal = removeTrack(track, 'remove', store);
  expect(invoke).not.toHaveBeenCalledWith('track_batch', expect.anything());
  finish({ ...track, inLibrary: true, isFavorite: true });
  await favorite;
  expect(await removal).toBe(true);
  expect(store.isInLibrary(track)).toBe(false);
  expect(store.isFavorite(track)).toBe(false);
});
it('keeps managed asset flags when enrichment supplies only remote metadata', () => {
  const store = new LibraryStore();
  store.remember({ ...track, inLibrary: true, downloaded: true, filePath: '/private/hash.opus' });
  store.replaceTrack({ ...track, title: 'Music title' });
  expect(store.snapshot(track)).toMatchObject({
    title: 'Music title',
    downloaded: true,
    inLibrary: true,
    filePath: '/private/hash.opus',
  });
});
it('does not reintroduce a deleted file path during metadata enrichment', () => {
  const store = new LibraryStore();
  store.remember({ ...track, downloaded: false });
  const merged = store.replaceTrack({ ...track, title: 'Music title', downloaded: true, filePath: 'old.opus' });
  expect(merged.downloaded).toBe(false);
  expect(merged.filePath).toBeUndefined();
  expect(store.snapshot(track)).toEqual(merged);
});
it('serializes toggles and recovers after a failed database write', async () => {
  const store = new LibraryStore();
  vi.mocked(invoke)
    .mockRejectedValueOnce('locked')
    .mockResolvedValueOnce({ ...track, isFavorite: true });
  await expect(store.action(track, 'favorite')).rejects.toBe('locked');
  await store.action(track, 'favorite');
  expect(store.isFavorite(track)).toBe(true);
});
it.each(['remove', 'delete-download'] as const)(
  'cancels a single track download plan and restores it with the same %s Undo',
  async (action) => {
    const downloads = new DownloadStore();
    const saved = {
      ...track,
      inLibrary: true,
      isFavorite: true,
      downloaded: true,
      filePath: '/private/hash.opus',
    };
    const store = new LibraryStore(downloads);
    store.remember(saved);
    downloads.jobs = [
      { jobId: 'matching', track, title: track.title, stage: 'interrupted', percent: null },
      {
        jobId: 'other',
        track: { ...track, youtubeId: 'other______', id: 'youtube:other______' },
        title: 'Other',
        stage: 'interrupted',
        percent: null,
      },
    ];
    const other = downloads.getJob('other');
    const id = changeId;
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command === 'track_batch') {
        expect(downloads.getJob('matching').stage).toBe('cancelled');
        await downloads.start(track, false);
        expect(downloads.jobIds).toEqual(['matching', 'other']);
        return {
          changeId: id,
          tracks: [
            {
              ...track,
              downloaded: false,
              inLibrary: action !== 'remove',
              isFavorite: action !== 'remove',
            },
          ],
        };
      }
    });
    expect(await removeTrack(saved, action, store)).toBe(true);
    expect(downloads.getJob('matching').cancelledByChange?.id).toBe(id);
    expect(downloads.getJob('other')).toBe(other);
    expect(store.snapshot(track)).toMatchObject({
      downloaded: false,
      inLibrary: action !== 'remove',
      isFavorite: action !== 'remove',
    });
    expect(store.snapshot(track).filePath).toBeUndefined();
    expect(
      vi.mocked(invoke).mock.calls.filter(([command]) => command === 'track_batch'),
    ).toHaveLength(1);
    await downloads.restoreCancelledSelection(id);
    expect(downloads.getJob('matching')).toMatchObject({
      stage: 'interrupted',
      cancelledByChange: undefined,
    });
  },
);
it('retries deletion after download repository initialization fails without losing the plan', async () => {
  const plan = {
    jobId: 'saved',
    track,
    title: track.title,
    stage: 'interrupted' as const,
    percent: null,
  };
  const read = vi
    .fn()
    .mockRejectedValueOnce(new Error('IDB unavailable'))
    .mockResolvedValue([plan]);
  const downloads = new DownloadStore({ read, apply: vi.fn().mockResolvedValue(undefined) });
  const store = new LibraryStore(downloads);
  store.remember({ ...track, inLibrary: true });
  vi.mocked(invoke).mockResolvedValue({ changeId, tracks: [{ ...track, inLibrary: false }] });
  expect(await removeTrack(track, 'remove', store)).toBe(false);
  expect(store.isInLibrary(track)).toBe(true);
  expect(invoke).not.toHaveBeenCalled();
  expect(await removeTrack(track, 'remove', store)).toBe(true);
  expect(read).toHaveBeenCalledTimes(2);
  expect(downloads.getJob('saved')).toMatchObject({
    stage: 'cancelled',
    cancelledByChange: { id: '12345678-1234-1234-1234-123456789abc' },
  });
});

it('does not overwrite a newer native mutation when an earlier lookup finishes late', async () => {
  const store = new LibraryStore();
  const old = { ...track, inLibrary: true, isFavorite: false };
  const current = { ...old, isFavorite: true };
  store.remember(old);
  let finish!: (tracks: (typeof old)[]) => void;
  vi.mocked(invoke).mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
  const hydration = store.hydrate([
    { ...old, queueEntryId: 'first' },
    { ...old, queueEntryId: 'second' },
  ]);
  store.applyTrack(current);
  finish([old, old]);
  expect(await hydration).toEqual([
    { ...current, queueEntryId: 'first' },
    { ...current, queueEntryId: 'second' },
  ]);
  expect(store.snapshot(track)).toEqual(current);
});
