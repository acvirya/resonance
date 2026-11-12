import { beforeEach, expect, it, vi } from 'vitest';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
import { listen } from '@tauri-apps/api/event';
import { invoke } from '@tauri-apps/api/core';
import { DownloadStore } from './downloads.svelte';
import { library } from './library.svelte';
const track = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube' as const,
  title: 'Song',
  duration: 1,
};

beforeEach(() => library.remember({ ...track, downloaded: false }));

it('does not create a job or call native tools for an already downloaded library snapshot', async () => {
  library.remember({ ...track, inLibrary: true, downloaded: true, filePath: '/private/hash.opus' });
  const store = new DownloadStore();
  await store.start(track);
  expect(store.jobs).toEqual([]);
  expect(listen).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalled();
});

it('subscribes before downloading, retains YouTube identity and releases listeners', async () => {
  const stop = vi.fn();
  vi.mocked(listen).mockResolvedValue(stop);
  const downloaded = {
    ...track,
    inLibrary: true,
    downloaded: true,
    filePath: '/private/hash.opus',
  };
  vi.mocked(invoke).mockResolvedValue(downloaded);
  library.remember({ ...track, inLibrary: false, downloaded: false });
  const store = new DownloadStore();
  await store.start(track);
  expect(listen).toHaveBeenCalledWith('download-progress', expect.any(Function));
  expect(invoke).toHaveBeenCalledWith(
    'download_track',
    expect.objectContaining({
      metadataSnapshot: track,
    }),
  );
  expect(store.jobs[0].stage).toBe('completed');
  expect(library.isInLibrary(track)).toBe(true);
  expect(vi.mocked(invoke).mock.calls.at(-1)?.[1]).not.toHaveProperty('folder');
  expect(stop).toHaveBeenCalledTimes(1);
});
it('reports cancellation, releases listeners and leaves the library unchanged', async () => {
  library.setTracks([]);
  const stop = vi.fn();
  vi.mocked(listen).mockResolvedValue(stop);
  vi.mocked(invoke).mockRejectedValue('Unduhan dibatalkan');
  const store = new DownloadStore();
  await store.start(track);
  expect(store.jobs[0].stage).toBe('cancelled');
  expect(library.tracks).toEqual([]);
  expect(stop).toHaveBeenCalledTimes(1);
});

it('cancels before listener registration without starting a native job', async () => {
  vi.mocked(invoke).mockReset();
  let ready!: (stop: () => void) => void;
  vi.mocked(listen).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        ready = resolve;
      }),
  );
  const store = new DownloadStore();
  const pending = store.start(track);
  await store.cancel(store.jobs[0].jobId);
  const stop = vi.fn();
  ready(stop);
  await pending;
  expect(invoke).not.toHaveBeenCalled();
  expect(stop).toHaveBeenCalledOnce();
  expect(store.jobs[0].stage).toBe('cancelled');
});
