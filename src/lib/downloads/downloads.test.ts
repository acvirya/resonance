import { beforeEach, expect, it, vi } from 'vitest';
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }));
import { listen } from '@tauri-apps/api/event';
import { invoke } from '@tauri-apps/api/core';
import { DownloadStore } from './downloads.svelte';
import { library } from '$lib/stores/library.svelte';
import { recoverJobs } from './download-session';
import type { DownloadJob } from './download-job';
import type { Track } from '$lib/types/music';
import { undo } from '$lib/stores/undo.svelte';
import { connectivity } from '$lib/stores/connectivity.svelte';
const track = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube' as const,
  title: 'Song',
  duration: 1,
};

beforeEach(() => library.remember({ ...track, downloaded: false }));
it('rejects coerced undo identifiers during download recovery', () => {
  const [job] = recoverJobs([{
    jobId: 'cancelled',
    track,
    stage: 'cancelled',
    cancelledByChange: { id: [crypto.randomUUID()], at: Date.now() },
  }]);
  expect(job.cancelledByChange).toBeUndefined();
});

it('rescans automatic downloads after a remote membership change only when enabled', async () => {
  const store = new DownloadStore({ read: async () => [], apply: vi.fn() });
  vi.mocked(invoke).mockResolvedValue([]);
  await store.refreshAutomaticMembership();
  expect(invoke).not.toHaveBeenCalled();
  await store.configureAutomatic('favorites');
  vi.mocked(invoke).mockClear();
  await store.refreshAutomaticMembership();
  expect(invoke).toHaveBeenCalledWith('automatic_download_candidates', { scope: 'favorites' });
});

it('prunes obsolete jobs after undo without restarting restored transfers', async () => {
  const store = new DownloadStore();
  vi.mocked(invoke).mockResolvedValue([]);
  await store.configureAutomatic('favorites');
  const favorite = { ...track, inLibrary: true, isFavorite: true };
  const removed = { ...favorite, id: 'youtube:12345678901', youtubeId: '12345678901' };
  const job = { title: track.title, percent: null, automatic: true as const };
  store.jobs = [
    { ...job, jobId: 'restored', stage: 'interrupted', track: favorite },
    { ...job, jobId: 'removed', stage: 'waiting', track: removed },
  ];
  vi.mocked(invoke).mockImplementation(async (command, input) => {
    if (command === 'library_tracks') return [favorite, { ...removed, isFavorite: false }];
    if (command === 'automatic_download_candidates' && !(input as { after?: string }).after)
      return [favorite];
    return [];
  });
  await store.refreshAutomaticMembership({ resumeInterrupted: false });
  expect(store.jobIds).toEqual(['restored']);
  expect(store.getJob('restored').stage).toBe('interrupted');
});

it('checks pending automatic jobs before starting a transfer under a new policy', async () => {
  const stale = { ...track, inLibrary: true, isFavorite: true };
  const store = new DownloadStore();
  store.jobs = [{
    jobId: 'old', title: track.title, track: stale, stage: 'queued', percent: null, automatic: true,
  }];
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'library_tracks') return [{ ...stale, isFavorite: false }];
    return [];
  });
  const scan = store.configureAutomatic('favorites');
  const disconnect = store.connectConnectivity();
  try {
    await scan;
    expect(store.jobIds).toEqual([]);
    expect(invoke).not.toHaveBeenCalledWith('download_track', expect.anything());
  } finally {
    disconnect();
  }
});

it.each(['read', 'write'])('keeps automatic work resumable after a failed membership %s', async (failure) => {
  const favorite = { ...track, inLibrary: true, isFavorite: true };
  const apply = vi.fn().mockResolvedValue(undefined);
  if (failure === 'write') apply.mockRejectedValueOnce(new Error('write failed'));
  const store = new DownloadStore({
    read: async () => [{
      jobId: 'saved', title: track.title, track: favorite, stage: 'queued', percent: null, automatic: true,
    }],
    apply,
  });
  let failRead = failure === 'read';
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'library_tracks') {
      if (failRead) throw new Error('read failed');
      return [favorite];
    }
    if (command === 'download_track') return { ...favorite, downloaded: true };
    return [];
  });

  await expect(store.configureAutomatic('favorites')).rejects.toThrow(failure + ' failed');
  expect(store.getJob('saved')).toMatchObject({ stage: 'interrupted', error: 'Error: ' + failure + ' failed' });
  expect(invoke).not.toHaveBeenCalledWith('download_track', expect.anything());
  failRead = false;
  await store.resumeInterrupted();
  await vi.waitFor(() => expect(store.getJob('saved').stage).toBe('completed'));
  expect(store.jobIds).toEqual(['saved']);
});

it('keeps the same automatic job and retry budget through repeated connection loss', async () => {
  vi.useFakeTimers();
  connectivity.online = true;
  const favorite = { ...track, inLibrary: true, isFavorite: true };
  library.remember(favorite);
  const store = new DownloadStore({ read: async () => [], apply: vi.fn() });
  const release = store.connectConnectivity();
  vi.mocked(listen).mockResolvedValue(vi.fn());
  let transfers = 0;
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'library_tracks') return [favorite];
    if (command === 'download_track') {
      if (++transfers <= 4) throw new Error('Connection reset by peer');
      return { ...favorite, downloaded: true };
    }
    return [];
  });
  try {
    store.jobs = [{
      jobId: 'saved', title: track.title, track: favorite, stage: 'queued', percent: null,
      automatic: true, networkRetries: 2,
    }];
    await store.configureAutomatic('favorites');
    await vi.advanceTimersByTimeAsync(1);
    expect(store.getJob('saved')).toMatchObject({ stage: 'waiting', networkRetries: 2 });
    connectivity.online = false;
    await vi.advanceTimersByTimeAsync(60_000);
    expect(transfers).toBe(1);
    connectivity.online = true;
    const resume = store.connectConnectivity();
    await vi.advanceTimersByTimeAsync(100_000);
    resume();
    expect(store.getJob('saved').stage).toBe('completed');
    expect(transfers).toBe(5);
  } finally {
    release();
    connectivity.online = true;
    vi.useRealTimers();
  }
});

it('wakes saved automatic jobs even when the candidate page is empty', async () => {
  const favorite = { ...track, inLibrary: true, isFavorite: true };
  const store = new DownloadStore({ read: async () => [], apply: vi.fn() });
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'library_tracks') return [favorite];
    if (command === 'download_track') return { ...favorite, downloaded: true };
    return [];
  });
  store.jobs = [{
    jobId: 'saved', title: track.title, track: favorite, stage: 'queued', percent: null, automatic: true,
  }];
  await store.configureAutomatic('favorites');
  await vi.waitFor(() => expect(store.getJob('saved').stage).toBe('completed'));
});

it('rechecks restored automatic jobs and uses fresh candidates over stale membership', async () => {
  const old = { ...track, inLibrary: true, isFavorite: true };
  const fresh = { ...old, id: 'youtube:12345678901', youtubeId: '12345678901' };
  library.remember({ ...fresh, isFavorite: false });
  const store = new DownloadStore({
    read: async () => [{ jobId: 'old', title: old.title, track: old, stage: 'interrupted', percent: null, automatic: true }],
    apply: vi.fn(async () => {}),
  });
  vi.mocked(invoke).mockImplementation(async (command, input) => {
    if (command === 'library_tracks') return [{ ...old, isFavorite: false }];
    if (command === 'automatic_download_candidates' && !(input as { after?: string }).after) return [fresh];
    return [];
  });
  connectivity.online = false;
  try {
    await store.configureAutomatic('favorites');
    expect(store.jobIds).toHaveLength(1);
    expect(store.getJob(store.jobIds[0])?.track).toEqual(fresh);
  } finally {
    connectivity.online = true;
  }
});

it('discards stale scan results and deduplicates current and restored jobs across policy changes', async () => {
  const favorite = { ...track, inLibrary: true, isFavorite: true };
  const other = {
    ...track,
    id: 'youtube:12345678901',
    youtubeId: '12345678901',
    inLibrary: true,
    isFavorite: false,
  };
  library.remember(favorite);
  library.remember(other);
  const repo = {
    read: async () => [
      { jobId: 'manual', title: other.title, track: other, stage: 'interrupted', percent: null },
    ],
    apply: vi.fn(async () => {}),
  };
  const store = new DownloadStore(repo);
  let resolveStale!: (tracks: Track[]) => void;
  vi.mocked(invoke).mockImplementation(async (command, input) => {
    const args = input as { after?: string; scope?: string } | undefined;
    if (command === 'library_tracks') return [favorite, other];
    if (command !== 'automatic_download_candidates' || args?.after) return [];
    if (args?.scope === 'favorites') return new Promise((resolve) => (resolveStale = resolve));
    return [favorite, other];
  });
  connectivity.online = false;
  try {
    const stale = store.configureAutomatic('favorites');
    await vi.waitFor(() => expect(resolveStale).toBeTypeOf('function'));
    const off = store.configureAutomatic('off');
    const latest = store.configureAutomatic('collections');
    resolveStale([favorite]);
    await Promise.all([stale, off, latest]);
    const id = store.jobIds[1];
    expect(store.jobIds).toEqual(['manual', id]);
    expect(store.getJob(id)).toMatchObject({ automatic: true, track: favorite });
    await store.updateAutomaticMembership([favorite, other]);
    await store.scanAutomatic();
    expect(store.jobIds).toEqual(['manual', id]);
    await store.configureAutomatic('off');
    expect(store.jobIds).toEqual(['manual']);
    expect(invoke).not.toHaveBeenCalledWith('download_track', expect.anything());
  } finally {
    connectivity.online = true;
  }
});

it('restarts storage checks when Undo restores a cancelled low-disk job after recovery', async () => {
  undo.entries = [];
  connectivity.online = true;
  const store = new DownloadStore({
    read: async () => [{
      jobId: 'disk', title: track.title, track, stage: 'interrupted', percent: null,
      storageBlocked: true, error: 'Disk space is low. Required free space: 300000000 bytes.',
    }],
    apply: vi.fn(),
  });
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'storage_can_resume') return true;
    if (command === 'download_track') return { ...track, downloaded: true };
    return [track];
  });
  await store.initialize();
  await store.cancel('disk');
  await store.resumeInterrupted();
  expect(store.storagePaused).toBe(false);
  await undo.undo();
  expect(store.storagePaused).toBe(true);
  vi.mocked(invoke).mockClear();
  await store.resumeInterrupted();
  expect(invoke).toHaveBeenCalledWith('storage_can_resume', { requiredBytes: 300000000 });
  await vi.waitFor(() => expect(store.getJob('disk').stage).toBe('completed'));
});

it('automatically resumes low-disk transfers with the same IDs after the disk has enough room', async () => {
  const favorite = { ...track, inLibrary: true, isFavorite: true };
  const other = {
    ...favorite,
    id: 'youtube:22345678901',
    youtubeId: '22345678901',
  };
  library.remember(favorite);
  library.remember(other);
  connectivity.online = true;
  vi.mocked(listen).mockResolvedValue(vi.fn());
  const transfer = vi.fn(async (snapshot: Track) => ({ ...snapshot, downloaded: true }));
  transfer.mockRejectedValueOnce(
    new Error('Disk space is low. Required free space: 300000000 bytes.'),
  );
  let diskReady = false;
  vi.mocked(invoke).mockImplementation(async (command, input) => {
    const args = input as { after?: string; metadataSnapshot?: Track } | undefined;
    if (command === 'library_tracks') return [favorite, other];
    if (command === 'automatic_download_candidates') return args?.after ? [] : [favorite, other];
    if (command === 'download_track') return transfer(args?.metadataSnapshot as Track);
    if (command === 'storage_can_resume') return diskReady;
    return [];
  });
  const store = new DownloadStore();
  vi.useFakeTimers();
  const release = store.connectConnectivity();
  try {
    const scan = store.configureAutomatic('favorites');
    await vi.advanceTimersByTimeAsync(20);
    await scan;
    expect(transfer).toHaveBeenCalledTimes(1);
    expect(store.storagePaused).toBe(true);
    expect(store.jobs.map((job) => job.stage)).toEqual(['interrupted', 'queued']);
    const ids = [...store.jobIds];
    await vi.advanceTimersByTimeAsync(5000);
    expect(invoke).toHaveBeenCalledWith('storage_can_resume', { requiredBytes: 300000000 });
    expect(transfer).toHaveBeenCalledTimes(1);
    diskReady = true;
    await vi.advanceTimersByTimeAsync(15_100);
    expect(store.jobs.map((job) => job.stage)).toEqual(['completed', 'completed']);
    expect(store.jobIds).toEqual(ids);
    expect(store.storagePaused).toBe(false);
    expect(transfer).toHaveBeenCalledTimes(3);
  } finally {
    release();
    vi.useRealTimers();
  }
});

it('replays the latest automatic scan after SQLite filled up before any job could be created', async () => {
  const candidate = { ...track, title: 'Recovered scan', inLibrary: true, downloaded: false };
  library.remember(candidate);
  const fetchCandidates = vi.fn(async () => [candidate]);
  fetchCandidates.mockRejectedValueOnce('database or disk is full');
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'storage_can_resume') return true;
    if (command === 'automatic_download_candidates')
      return (args as { after?: string }).after ? [] : fetchCandidates();
    if (command === 'download_track') return { ...candidate, downloaded: true };
    return [];
  });
  const store = new DownloadStore();
  await store.configureAutomatic('collections');
  expect(store.storagePaused).toBe(true);
  expect(store.jobs).toHaveLength(0);
  await store.configureAutomatic('favorites');
  await store.configureAutomatic('collections');
  await store.resumeInterrupted();
  await vi.waitFor(() => expect(store.jobs).toMatchObject([{ stage: 'completed' }]));
  expect(fetchCandidates).toHaveBeenCalledTimes(2);
});

it('drops the space requirement of a cancelled job so smaller downloads can resume', async () => {
  const blocked = { ...track, inLibrary: true };
  const remaining = { ...blocked, id: 'youtube:33334444444', youtubeId: '33334444444' };
  library.remember(blocked);
  library.remember(remaining);
  const store = new DownloadStore({
    read: async () =>
      recoverJobs([
        {
          jobId: 'large',
          track: blocked,
          stage: 'failed',
          error: 'Disk space is low. Required free space: 1500000000 bytes.',
        },
      ]),
    apply: async () => {},
  });
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'storage_can_resume')
      return (args as { requiredBytes: number }).requiredBytes === 0;
    if (command === 'download_track') return { ...remaining, downloaded: true };
    return [];
  });
  await store.initialize();
  const transfer = store.start(remaining, false);
  await store.resumeInterrupted();
  expect(store.storagePaused).toBe(true);
  await store.cancel('large', false);
  await store.resumeInterrupted();
  await transfer;
  expect(store.jobs.map((job) => job.stage)).toEqual(['cancelled', 'completed']);
});

it('keeps the same durable job through repeated IndexedDB quota errors', async () => {
  let writable = false;
  const apply = vi.fn(async () => {
    if (!writable) throw new DOMException('Storage exhausted', 'QuotaExceededError');
  });
  const store = new DownloadStore({ read: async () => [], apply });
  vi.mocked(listen).mockResolvedValue(vi.fn());
  const transfer = vi.fn(async () => ({ ...track, downloaded: true }));
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'storage_can_resume') return true;
    if (command === 'download_track') return transfer();
    return [];
  });
  await expect(store.start(track, false)).rejects.toThrow('Storage exhausted');
  const [id] = store.jobIds;
  await store.resumeInterrupted();
  expect(store.getJob(id)).toMatchObject({ stage: 'interrupted', storageBlocked: true });
  expect(transfer).not.toHaveBeenCalled();
  writable = true;
  await store.resumeInterrupted();
  await vi.waitFor(() => expect(store.getJob(id).stage).toBe('completed'));
  expect(store.jobIds).toEqual([id]);
  expect(transfer).toHaveBeenCalledTimes(1);
});

it('recovers only disk-blocked rows and leaves explicitly cancelled jobs alone after reopening', () => {
  const old = { track, error: 'There is not enough space on the disk. (os error 112)' };
  expect(
    recoverJobs([
      { ...old, jobId: 'disk', stage: 'failed' },
      { ...old, jobId: 'cancelled', stage: 'cancelled' },
      { track, jobId: 'other', stage: 'failed', error: 'Private video' },
    ]),
  ).toMatchObject([
    { jobId: 'disk', stage: 'interrupted', storageBlocked: true },
    { jobId: 'cancelled', stage: 'cancelled' },
    { jobId: 'other', stage: 'failed' },
  ]);
});
it('only actual network transfer progress can clear a source outage, not cache promotion', async () => {
  connectivity.online = true;
  connectivity.source = 'unreachable';
  let progress!: (event: { payload: { jobId: string; percent: number; stage: string } }) => void;
  vi.mocked(listen).mockImplementation(async (_event, handler) => {
    progress = handler as typeof progress;
    return vi.fn<() => void>();
  });
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'download_track') return { ...track, downloaded: true };
    return [];
  });
  const cached = new DownloadStore();
  await cached.start(track, false);
  expect(connectivity.source).toBe('unreachable');
  library.remember({ ...track, downloaded: false });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'download_track') {
      progress({ payload: { jobId: (args as any).jobId, percent: 10, stage: 'downloading' } });
      return { ...track, downloaded: true };
    }
    return [];
  });
  await new DownloadStore().start(track, false);
  expect(connectivity.source).toBe('reachable');
});
it('backs off transient failures on the same job and caps automatic retries', async () => {
  vi.useFakeTimers();
  connectivity.online = true;
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockRejectedValue(new Error('Connection timed out'));
  const store = new DownloadStore();
  const release = store.connectConnectivity();
  try {
    const done = store.start(track, false);
    await vi.advanceTimersByTimeAsync(1);
    const id = store.jobIds[0];
    expect(store.getJob(id)).toMatchObject({ stage: 'waiting', networkRetries: 1 });
    const duplicate = store.start(track, false);
    await vi.advanceTimersByTimeAsync(45_000);
    await Promise.all([done, duplicate]);
    expect(store.jobIds).toEqual([id]);
    expect(store.getJob(id).stage).toBe('failed');
    expect(invoke).toHaveBeenCalledTimes(4);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(invoke).toHaveBeenCalledTimes(4);
  } finally {
    release();
    vi.useRealTimers();
  }
});
it('waits without spending retries while offline and cancels pending recovery', async () => {
  vi.useFakeTimers();
  connectivity.online = false;
  vi.mocked(invoke).mockClear();
  const store = new DownloadStore();
  const release = store.connectConnectivity();
  try {
    const done = store.start(track, false);
    const id = store.jobIds[0];
    expect(store.getJob(id)).toMatchObject({ stage: 'waiting' });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(invoke).not.toHaveBeenCalled();
    await store.cancel(id, false);
    await done;
    connectivity.online = true;
    await vi.advanceTimersByTimeAsync(60_000);
    expect(store.getJob(id).stage).toBe('cancelled');
    expect(invoke).not.toHaveBeenCalled();
  } finally {
    connectivity.online = true;
    release();
    vi.useRealTimers();
  }
});
it('hands off the next job to the backend scheduler only after the failed transfer settles', async () => {
  vi.useFakeTimers();
  try {
    const next = { ...track, id: 'youtube:12345678901', youtubeId: '12345678901' };
    library.remember({ ...next, downloaded: false });
    connectivity.source = 'reachable';
    vi.mocked(listen).mockResolvedValue(vi.fn());
    const starts: number[] = [];
    vi.mocked(invoke).mockImplementation(async (command) => {
      if (command !== 'download_track') return [];
      starts.push(Date.now());
      if (starts.length === 1) {
        await new Promise(resolve => setTimeout(resolve, 2000));
        throw 'Video unavailable';
      }
      return { ...next, downloaded: true };
    });
    const store = new DownloadStore();
    void store.start(track, false);
    void store.start(next, false);
    await vi.advanceTimersByTimeAsync(1999);
    expect(starts).toHaveLength(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(starts[1] - starts[0]).toBe(2000);
  } finally {
    vi.useRealTimers();
  }
});

it('pauses the queue on HTTP 403, retries the same job three times, then advances', async () => {
  vi.useFakeTimers();
  try {
    const next = { ...track, id: 'youtube:12345678901', youtubeId: '12345678901' };
    library.remember({ ...next, downloaded: false });
    connectivity.source = 'reachable';
    let progress!: Parameters<typeof listen>[1];
    vi.mocked(listen).mockImplementation(async (_, handler) => {
      progress = handler;
      return vi.fn<() => void>();
    });
    const attempts: { youtubeId: string; jobId: string; excludedProvider?: string }[] = [];
    vi.mocked(invoke).mockImplementation(async (command, args) => {
      if (command !== 'download_track') return [];
      const attempt = args as (typeof attempts)[number];
      attempts.push(attempt);
      if (attempt.youtubeId === track.youtubeId) {
        progress({ event: 'download-progress', id: 1, payload: {
          jobId: attempt.jobId,
          stage: 'downloading',
          percent: null,
          provider: attempt.excludedProvider === 'yt-dlp' ? 'newpipe' : 'yt-dlp',
        } });
        throw 'HTTP Error 403: Forbidden';
      }
      return { ...next, downloaded: true };
    });
    const store = new DownloadStore();
    const first = store.start(track, false);
    const second = store.start(next, false);
    await vi.advanceTimersByTimeAsync(0);
    const [firstId, secondId] = store.jobIds;
    for (let retries = 1; retries <= 3; retries++) {
      expect(store.getJob(firstId)).toMatchObject({ stage: 'cooldown', forbiddenRetries: retries });
      expect(store.getJob(secondId).stage).toBe('queued');
      await vi.advanceTimersByTimeAsync(59_999);
      expect(attempts).toHaveLength(retries);
      await vi.advanceTimersByTimeAsync(1);
      expect(attempts.at(-1)?.jobId).toBe(firstId);
    }
    await first;
    expect(store.getJob(firstId)).toMatchObject({ stage: 'failed', forbiddenRetries: 3 });
    expect(connectivity.source).toBe('reachable');
    await vi.advanceTimersByTimeAsync(59_999);
    expect(attempts).toHaveLength(4);
    await vi.advanceTimersByTimeAsync(1);
    await second;
    expect(attempts.map(({ excludedProvider }) => excludedProvider)).toEqual([
      undefined, 'yt-dlp', 'newpipe', 'yt-dlp', undefined,
    ]);
    expect(attempts.map(({ jobId }) => jobId)).toEqual([
      firstId,
      firstId,
      firstId,
      firstId,
      secondId,
    ]);
    expect(store.getJob(secondId).stage).toBe('completed');
  } finally {
    vi.useRealTimers();
  }
});

it('cancels a forbidden job without lifting the source cooldown', async () => {
  vi.useFakeTimers();
  try {
    const next = { ...track, id: 'youtube:12345678902', youtubeId: '12345678902' };
    library.remember({ ...next, downloaded: false });
    vi.mocked(listen).mockResolvedValue(vi.fn());
    vi.mocked(invoke)
      .mockRejectedValueOnce('The audio server returned HTTP 403 Forbidden')
      .mockResolvedValue({ ...next, downloaded: true });
    const store = new DownloadStore();
    const done = store.start(track, false);
    await vi.advanceTimersByTimeAsync(0);
    const [id] = store.jobIds;
    expect(store.getJob(id).stage).toBe('cooldown');
    await store.cancel(id, false);
    await done;
    const following = store.start(next, false);
    await vi.advanceTimersByTimeAsync(59_999);
    expect(store.getJob(id).stage).toBe('cancelled');
    expect(invoke).toHaveBeenCalledOnce();
    await vi.advanceTimersByTimeAsync(1);
    await following;
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke).toHaveBeenLastCalledWith(
      'download_track',
      expect.objectContaining({ youtubeId: next.youtubeId }),
    );
  } finally {
    vi.useRealTimers();
  }
});

it('respects the stored HTTP 403 deadline and attempt count when resuming', async () => {
  vi.useFakeTimers();
  try {
    const store = new DownloadStore({
      read: async () =>
        recoverJobs([
          {
            jobId: 'persisted',
            track,
            stage: 'cooldown',
            forbiddenRetries: 3,
            forbiddenUntil: Date.now() + 15_000,
          },
        ]),
      apply: async () => {},
    });
    vi.mocked(listen).mockResolvedValue(vi.fn());
    vi.mocked(invoke).mockRejectedValue('The audio server returned HTTP 403 Forbidden');
    const resume = store.resumeInterrupted();
    await vi.advanceTimersByTimeAsync(14_999);
    await resume;
    expect(invoke).not.toHaveBeenCalled();
    expect(store.getJob('persisted').stage).toBe('queued');
    await vi.advanceTimersByTimeAsync(1);
    expect(invoke).toHaveBeenCalledOnce();
    expect(store.getJob('persisted')).toMatchObject({ stage: 'failed', forbiddenRetries: 3 });
  } finally {
    vi.useRealTimers();
  }
});
it('never retries a permanent video failure automatically', async () => {
  connectivity.online = true;
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockRejectedValue(new Error('Private video'));
  const store = new DownloadStore();
  await store.start(track, false);
  expect(store.jobs[0].stage).toBe('failed');
  expect(invoke).toHaveBeenCalledTimes(1);
});
it('expires retained cancellation plans without scanning other jobs or requiring an app restart', async () => {
  vi.useFakeTimers();
  try {
    const store = new DownloadStore();
    const id = '12345678-1234-1234-1234-123456789abc';
    store.jobs = [
      {
        jobId: 'cancelled',
        track,
        title: track.title,
        stage: 'cancelled',
        percent: null,
        cancelledByChange: { id, at: Date.now() },
      },
      { jobId: 'other', track, title: track.title, stage: 'interrupted', percent: null },
    ];
    const other = store.getJob('other');
    expect(store.canClearHistory).toBe(false);
    store.clearHistory();
    expect(store.getJob('cancelled').cancelledByChange?.id).toBe(id);
    await vi.advanceTimersByTimeAsync(86_400_000);
    expect(store.canClearHistory).toBe(true);
    expect(store.getJob('cancelled').cancelledByChange).toBeUndefined();
    expect(store.getJob('other')).toBe(other);
    store.clearHistory();
    expect(store.jobIds).toEqual(['other']);
    expect(store.canClearHistory).toBe(false);
  } finally {
    vi.useRealTimers();
  }
});
it('cancels matching queued plans before deletion and durably restores them as interrupted with the same Undo', async () => {
  let saved: DownloadJob[] = [
    { jobId: 'waiting', track, title: track.title, stage: 'interrupted', percent: null },
  ];
  const repo = {
    read: async () => recoverJobs(saved),
    apply: async ({ upsert, remove }: { upsert: DownloadJob[]; remove: string[] }) => {
      const index = new Map(saved.map((job) => [job.jobId, job]));
      for (const id of remove) index.delete(id);
      for (const job of upsert) index.set(job.jobId, structuredClone(job));
      saved = [...index.values()];
    },
  };
  const store = new DownloadStore(repo);
  const id = '12345678-1234-1234-1234-123456789abc';
  const mutation = vi.fn(async () => {
    expect(store.getJob('waiting').stage).toBe('cancelled');
    expect(store.canClearHistory).toBe(false);
    store.clearHistory();
    await store.start(track, false); // A stale enqueue cannot revive a deleted source.
    expect(store.jobIds).toEqual(['waiting']);
    return { changeId: id, tracks: [] };
  });
  await store.withCancelledSources([track], mutation);
  expect(saved[0].cancelledByChange?.id).toBe(id);
  const restarted = new DownloadStore(repo);
  await restarted.initialize();
  await restarted.restoreCancelledSelection(id);
  expect(restarted.getJob('waiting')).toMatchObject({
    stage: 'interrupted',
    cancelledByChange: undefined,
  });
  expect(invoke).not.toHaveBeenCalled();
  expect(mutation).toHaveBeenCalledOnce();
});
it('keeps deletion failure recoverable and releases the source guard', async () => {
  const store = new DownloadStore();
  store.jobs = [
    { jobId: 'waiting', track, title: track.title, stage: 'interrupted', percent: null },
  ];
  await expect(
    store.withCancelledSources([track], async () => {
      store.clearHistory();
      throw new Error('database busy');
    }),
  ).rejects.toThrow('database busy');
  expect(store.getJob('waiting').stage).toBe('interrupted');
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockResolvedValue({ ...track, downloaded: true });
  await store.start(track, false);
  expect(store.jobs.at(-1)?.stage).toBe('completed');
});
it('retries a failed initial read once for concurrent callers and preserves unsaved session jobs', async () => {
  const local = { jobId: 'local', title: track.title, track, stage: 'interrupted', percent: null };
  const saved = { ...local, jobId: 'saved' };
  const read = vi
    .fn()
    .mockRejectedValueOnce(new Error('IDB unavailable'))
    .mockResolvedValue([saved]);
  const store = new DownloadStore({ read, apply: vi.fn() });
  store.jobs = [local];
  const first = store.initialize();
  expect(store.initialize()).toBe(first);
  await expect(first).rejects.toThrow('IDB unavailable');
  expect(store.jobs).toEqual([local]);
  const retry = store.initialize();
  expect(store.initialize()).toBe(retry);
  await retry;
  expect(read).toHaveBeenCalledTimes(2);
  expect(store.jobs.map((job) => job.jobId)).toEqual(['saved', 'local']);
  await store.initialize();
  expect(read).toHaveBeenCalledTimes(2);
});
it('retries reconciliation without reloading or overwriting changes after a successful IDB read', async () => {
  const read = vi
    .fn()
    .mockResolvedValue([
      { jobId: 'restored', title: track.title, track, stage: 'completed', percent: 100 },
    ]);
  const store = new DownloadStore({ read, apply: vi.fn() });
  vi.mocked(invoke)
    .mockRejectedValueOnce(new Error('IPC unavailable'))
    .mockResolvedValue([{ ...track, downloaded: true }]);
  await expect(store.initialize()).rejects.toThrow('IPC unavailable');
  store.jobs = [
    ...store.jobs,
    { jobId: 'local', title: track.title, track, stage: 'interrupted', percent: null },
  ];
  await store.initialize();
  expect(read).toHaveBeenCalledOnce();
  expect(store.jobs.map((job) => job.jobId)).toEqual(['restored', 'local']);
  expect(store.jobs[0].stage).toBe('completed');
});
it('reconciles restored completed jobs against actual catalogue assets and enables retry for missing audio', async () => {
  vi.mocked(invoke).mockResolvedValue([{ ...track, inLibrary: true, downloaded: false }]);
  const store = new DownloadStore({
    read: async () => [
      { jobId: 'old', title: track.title, track, stage: 'completed', percent: 100 },
    ],
    apply: vi.fn(),
  });
  await store.initialize();
  expect(store.jobs[0]).toMatchObject({
    stage: 'failed',
    track: { inLibrary: true, downloaded: false },
  });
  expect(store.jobs[0].error).toContain('Retry');
});
it('reconciles only changed jobs using the published catalogue snapshots', async () => {
  const store = new DownloadStore();
  const saved = { ...track, inLibrary: true, downloaded: false };
  const completed: DownloadJob = {
    jobId: 'changed',
    title: track.title,
    track: { ...track, downloaded: true },
    stage: 'completed',
    percent: 100,
  };
  const unaffected = {
    ...completed,
    jobId: 'unaffected',
    track: { ...completed.track, id: 'youtube:abcdefghij0', youtubeId: 'abcdefghij0' },
  };
  store.jobs = [completed, unaffected];
  library.remember(saved);

  await store.reconcile(new Map([[saved.id, saved]]));

  expect(store.getJob('changed')).toMatchObject({ track: saved, stage: 'failed' });
  expect(store.getJob('unaffected')).toEqual(unaffected);
  expect(invoke).not.toHaveBeenCalled();
});
it('marks a restored job retryable when the current catalogue has no row for its source', async () => {
  const stale = { ...track, inLibrary: true, isFavorite: true, downloaded: true };
  vi.mocked(invoke).mockResolvedValue([]);
  const apply = vi.fn();
  const store = new DownloadStore({
    read: async () => [
      { jobId: 'old', title: track.title, track: stale, stage: 'completed', percent: 100 },
    ],
    apply,
  });
  await store.initialize();
  expect(store.jobs[0]).toMatchObject({
    jobId: 'old',
    stage: 'failed',
    track: { title: track.title, inLibrary: false, isFavorite: false, downloaded: false },
  });
  expect(apply).toHaveBeenCalledWith({ upsert: [store.jobs[0]], remove: [] });
});
it('preserves a job changed while reconciliation waits on the catalogue', async () => {
  const store = new DownloadStore();
  const completed: DownloadJob = {
    jobId: 'old',
    title: track.title,
    track,
    stage: 'completed',
    percent: 100,
  };
  store.jobs = [completed];
  let release!: (rows: unknown[]) => void;
  vi.mocked(invoke).mockReturnValueOnce(
    new Promise((resolve) => {
      release = resolve;
    }),
  );
  const checking = store.reconcile();
  const restarted: DownloadJob = { ...completed, stage: 'queued', percent: null };
  store.jobs = [restarted];
  release([]);
  await checking;
  expect(store.jobs).toEqual([restarted]);
});
it('undoes history and cancellation without rewinding unrelated transfers or later additions', async () => {
  undo.entries = [];
  const store = new DownloadStore();
  const active = { jobId: 'active', title: track.title, track, stage: 'downloading', percent: 10 };
  const failed = { ...active, jobId: 'failed', stage: 'failed' };
  const queued = { ...active, jobId: 'queued', stage: 'queued' };
  const added = { ...active, jobId: 'new', stage: 'waiting' };
  const progressed = { ...active, percent: 80 };
  store.jobs = [queued, failed, active];
  store.clearHistory();
  store.jobs = [queued, progressed, added];
  await undo.undo();
  expect(store.jobs).toEqual([queued, failed, progressed, added]);
  await store.cancel('queued');
  await undo.undo();
  expect(store.getJob('queued').stage).toBe('interrupted');
  expect(store.getJob('active')).toBe(progressed);
  expect(store.getJob('new')).toBe(added);
  expect(store.activeCount).toBe(2);
});

it('stops adding playlist chunks on undo and leaves the previous queue intact', async () => {
  undo.entries = [];
  const store = new DownloadStore();
  const waiting = { jobId: 'old', title: track.title, track, stage: 'waiting', percent: null };
  store.jobs = [waiting];
  const songs = Array.from({ length: 250 }, (_, i) => ({
    ...track, id: `youtube:${String(i).padStart(11, '0')}`, youtubeId: String(i).padStart(11, '0'),
  }));
  connectivity.online = false;
  try {
    const batch = store.startMany(songs);
    expect(store.jobIds).toHaveLength(101);
    await undo.undo();
    await batch;
    expect(store.jobs).toEqual([waiting]);
    expect(store.activeCount).toBe(1);
  } finally {
    connectivity.online = true;
  }
});

it('undoes clearing history and cancelling a recovered job without silently restarting transfers', async () => {
  undo.entries = [];
  const store = new DownloadStore();
  store.jobs = [
    { jobId: 'recovered', title: track.title, track, stage: 'interrupted', percent: null },
  ];
  await store.cancel('recovered');
  expect(store.jobs[0].stage).toBe('cancelled');
  await undo.undo();
  expect(store.jobs[0].stage).toBe('interrupted');
  store.clearHistory();
  expect(store.jobs[0].stage).toBe('interrupted');
  await store.cancel('recovered');
  store.clearHistory();
  expect(store.jobs).toEqual([]);
  await undo.undo();
  expect(store.jobs[0].stage).toBe('cancelled');
  expect(invoke).not.toHaveBeenCalled();
});

it('durably queues work before native transfer and restores interrupted jobs without auto-starting', async () => {
  let saved: DownloadJob[] = [];
  const repo = {
    read: async () => recoverJobs(saved),
    apply: async ({ upsert, remove }: { upsert: DownloadJob[]; remove: string[] }) => {
      const records = new Map(saved.map((job) => [job.jobId, job]));
      remove.forEach((id) => records.delete(id));
      upsert.forEach((job) => records.set(job.jobId, structuredClone(job)));
      saved = [...records.values()];
    },
  };
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === 'download_track') {
      expect(saved).toHaveLength(1);
      throw new Error('Application closed');
    }
  });
  const original = new DownloadStore(repo);
  await original.start(track);
  saved = [{ ...saved[0], stage: 'downloading' }];
  vi.mocked(invoke).mockClear();
  const restored = new DownloadStore(repo);
  await restored.initialize();
  expect(restored.jobs[0].stage).toBe('interrupted');
  expect(invoke).not.toHaveBeenCalled();
  vi.mocked(invoke).mockResolvedValue({ ...track, downloaded: true });
  await restored.resumeInterrupted();
  await vi.waitFor(() => expect(restored.jobs.at(-1)?.stage).toBe('completed'));
});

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
it.each(['Download cancelled', new Error('Download cancelled')])(
  'reports cancellation, releases listeners and leaves the library unchanged (%s)',
  async (error) => {
    const before = library.snapshot(track);
    const stop = vi.fn();
    vi.mocked(listen).mockResolvedValue(stop);
    vi.mocked(invoke).mockRejectedValue(error);
    const store = new DownloadStore();
    await store.start(track);
    expect(store.jobs[0].stage).toBe('cancelled');
    expect(library.snapshot(track)).toEqual(before);
    expect(stop).toHaveBeenCalledTimes(1);
  },
);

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

it('keeps the active transfer when cancelling an older interrupted job for the same source', async () => {
  const store = new DownloadStore();
  store.jobs = [{ jobId: 'old', title: track.title, track, stage: 'interrupted', percent: null }];
  let finish!: (value: Track) => void;
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(() => new Promise((resolve) => (finish = resolve)));
  const active = store.start(track, false);
  await vi.waitFor(() => expect(finish).toBeDefined());
  await store.cancel('old', false);
  const duplicate = store.start(track, false);
  expect(store.jobIds).toHaveLength(2);
  finish({ ...track, downloaded: true });
  await Promise.all([active, duplicate]);
  expect(invoke).toHaveBeenCalledTimes(1);
});

it('bounds transfers, deduplicates sources, and cancels queued jobs without native requests', async () => {
  vi.mocked(listen).mockResolvedValue(vi.fn());
  const pending = new Map<string, (value: unknown) => void>();
  vi.mocked(invoke).mockImplementation((command, args) => {
    if (command !== 'download_track') return Promise.resolve();
    const id = (args as { youtubeId: string }).youtubeId;
    return new Promise((resolve) => pending.set(id, resolve));
  });
  const store = new DownloadStore();
  const songs = [0, 1, 2, 3].map((n) => ({
    ...track,
    id: `youtube:abcdefghij${n}`,
    youtubeId: `abcdefghij${n}`,
  }));
  for (const song of songs) library.remember({ ...song, downloaded: false });
  vi.useFakeTimers();
  try {
    const batch = store.startMany([...songs, songs[0]]);
    await vi.advanceTimersByTimeAsync(1);
    await batch;
    expect([...pending.keys()]).toEqual([songs[0].youtubeId]);
    expect(store.jobs).toHaveLength(4);
    await store.cancel(store.jobs[2].jobId);
    pending.get(songs[0].youtubeId)!({ ...songs[0], downloaded: true });
    await vi.advanceTimersByTimeAsync(0);
    expect([...pending.keys()]).toEqual(songs.slice(0, 2).map((song) => song.youtubeId));
    pending.get(songs[1].youtubeId)!({ ...songs[1], downloaded: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(pending.has(songs[2].youtubeId)).toBe(false);
    pending.get(songs[3].youtubeId)!({ ...songs[3], downloaded: true });
    await vi.advanceTimersByTimeAsync(0);
    expect(store.activeCount).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

it('retries failed transfers and clears history without removing active jobs', async () => {
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke)
    .mockRejectedValueOnce('Private video')
    .mockResolvedValueOnce({ ...track, downloaded: true });
  const store = new DownloadStore();
  await store.start(track);
  expect(store.jobs[0].stage).toBe('failed');
  const jobId = store.jobs[0].jobId;
  vi.useFakeTimers();
  try {
    store.retry(jobId);
    store.retry(jobId);
    await vi.advanceTimersByTimeAsync(0);
    expect(store.jobs.at(-1)?.stage).toBe('completed');
  } finally {
    vi.useRealTimers();
  }
  expect(store.jobs).toHaveLength(1);
  expect(store.jobs[0].jobId).toBe(jobId);
  expect(store.jobs[0].error).toBeUndefined();
  expect(vi.mocked(invoke).mock.calls.filter(([name]) => name === 'download_track')).toHaveLength(
    2,
  );
  store.clearHistory();
  expect(store.jobs).toHaveLength(0);
});

it('cancels download requests still waiting for the saved queue', async () => {
  const saved = Promise.withResolvers<DownloadJob[]>();
  const store = new DownloadStore({ read: () => saved.promise, apply: vi.fn() });
  const batch = vi.spyOn(library, 'batch');
  try {
    const pending = [store.start(track), store.startMany([track]), store.startSelection([track])];
    await store.cancelAll();
    saved.resolve([]);
    await Promise.all(pending);
    expect(batch).not.toHaveBeenCalled();
    expect(store.jobs).toEqual([]);
  } finally {
    batch.mockRestore();
  }
});

it('does not resume interrupted downloads after Cancel all during a storage probe', async () => {
  const probe = Promise.withResolvers<boolean>();
  const job = { title: track.title, track, stage: 'interrupted' as const, percent: null };
  const store = new DownloadStore({
    read: async () => [
      { ...job, jobId: 'blocked', storageBlocked: true },
      { ...job, jobId: 'manual' },
    ],
    apply: vi.fn(),
  });
  await store.initialize();
  vi.mocked(invoke).mockReturnValueOnce(probe.promise);
  const resume = store.resumeInterrupted();
  expect(invoke).toHaveBeenCalledWith('storage_can_resume', expect.anything());
  await store.cancelAll();
  probe.resolve(true);
  await resume;
  expect(store.getJob('blocked').stage).toBe('cancelled');
  expect(store.getJob('manual').stage).toBe('interrupted');
});

it('cancels a large batch while yielding and prevents later chunks from being enqueued', async () => {
  const listeners: ((stop: () => void) => void)[] = [];
  vi.mocked(listen).mockImplementation(() => new Promise((resolve) => listeners.push(resolve)));
  vi.mocked(invoke).mockReset();
  const store = new DownloadStore();
  const songs = Array.from({ length: 5000 }, (_, index) => ({
    ...track,
    id: `youtube:${String(index).padStart(11, '0')}`,
    youtubeId: String(index).padStart(11, '0'),
  }));
  const batch = store.startMany([...songs, ...songs]);
  expect(store.jobs).toHaveLength(100);
  await store.cancelAll();
  listeners.forEach((ready) => ready(vi.fn()));
  await batch;
  await vi.waitFor(() => expect(store.activeCount).toBe(0));
  expect(store.jobs.length).toBeLessThanOrEqual(100);
  expect(invoke).not.toHaveBeenCalled();
  // Cancelling also releases source deduplication so retry can create a fresh job.
  store.retry(store.jobs[0].jobId);
  expect(store.activeCount).toBe(1);
  listeners.at(-1)!(vi.fn());
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledOnce());
});

it('coalesces progress and persists only the changed job without replacing terminal state', async () => {
  vi.useFakeTimers();
  try {
    let progress!: (event: { payload: { jobId: string; percent: number; stage: string } }) => void;
    vi.mocked(listen).mockImplementation(async (_event, handler) => {
      progress = handler as typeof progress;
      return vi.fn<() => void>();
    });
    let finish!: (value: unknown) => void;
    vi.mocked(invoke).mockImplementation((command) =>
      command === 'download_track'
        ? new Promise((resolve) => {
            finish = resolve;
          })
        : Promise.resolve(),
    );
    const saved = Array.from({ length: 2000 }, (_, i) => ({
      jobId: `failed-${i}`,
      title: track.title,
      track,
      stage: 'failed',
      percent: null,
    }));
    const apply = vi.fn().mockResolvedValue(undefined);
    const store = new DownloadStore({ read: async () => saved, apply });
    const pending = store.start(track);
    await vi.advanceTimersByTimeAsync(0);
    const id = store.jobs.at(-1)!.jobId;
    apply.mockClear();
    for (let percent = 0; percent < 100; percent++)
      progress({ payload: { jobId: id, percent, stage: 'downloading' } });
    expect(store.jobs.at(-1)!.percent).toBeNull();
    await vi.advanceTimersByTimeAsync(200);
    expect(store.jobs.at(-1)!.percent).toBe(99);
    expect(apply).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1000);
    expect(apply).toHaveBeenCalledOnce();
    expect(apply.mock.calls[0][0].upsert).toHaveLength(1);
    expect(apply.mock.calls[0][0].upsert[0]).toMatchObject({ jobId: id, percent: 99 });
    // A final queued native event must not overwrite completion on the next UI tick.
    progress({ payload: { jobId: id, percent: 99, stage: 'downloading' } });
    finish({ ...track, downloaded: true });
    await pending;
    await vi.advanceTimersByTimeAsync(2000);
    expect(store.jobs.at(-1)!.stage).toBe('completed');
  } finally {
    vi.useRealTimers();
  }
});

it('keeps a queued transfer interruptible when another scheduler runs during a failing write', async () => {
  let rejectWrite!: (error: Error) => void;
  const apply = vi
    .fn()
    .mockImplementationOnce(() => new Promise<void>((_, reject) => (rejectWrite = reject)))
    .mockResolvedValue(undefined);
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockResolvedValue({ ...track, downloaded: true });
  const store = new DownloadStore({ read: async () => [], apply });
  const result = store.start(track, false);
  await vi.waitFor(() => expect(apply).toHaveBeenCalledOnce());
  const scan = store.configureAutomatic('off');
  rejectWrite(new Error('Quota exceeded'));
  await expect(result).rejects.toThrow('Quota exceeded');
  await scan;
  expect(store.jobs[0].stage).toBe('interrupted');
  expect(invoke).not.toHaveBeenCalledWith('download_track', expect.anything());
});

it('keeps a job resumable when persisting the preparing stage fails', async () => {
  const apply = vi.fn().mockResolvedValueOnce(undefined)
    .mockRejectedValueOnce(new Error('Database unavailable')).mockResolvedValue(undefined);
  const store = new DownloadStore({ read: async () => [], apply });
  await store.start(track);
  expect(store.jobs[0]).toMatchObject({ stage: 'interrupted', error: 'Error: Database unavailable' });
  expect(invoke).not.toHaveBeenCalledWith('download_track', expect.anything());
});

it('does not reserve a source for a retry removed by clearing history', async () => {
  const store = new DownloadStore({ read: async () => [], apply: vi.fn() });
  await store.initialize();
  store.jobs = [{ jobId: 'failed', title: track.title, track, stage: 'failed', percent: null }];
  store.retry('failed');
  store.clearHistory();
  await Promise.resolve();
  vi.mocked(invoke).mockResolvedValue({ ...track, downloaded: true });
  await store.start(track);
  expect(store.jobs[0].stage).toBe('completed');
});

it('retains unsaved jobs after a quota error and resumes the same row after storage recovers', async () => {
  const apply = vi
    .fn()
    .mockRejectedValueOnce(new DOMException('Disk quota full', 'QuotaExceededError'))
    .mockResolvedValue(undefined);
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockResolvedValue({ ...track, downloaded: true });
  const store = new DownloadStore({ read: async () => [], apply });
  await expect(store.start(track)).rejects.toThrow('Disk quota full');
  expect(invoke).not.toHaveBeenCalled();
  expect(store.jobs[0].stage).toBe('interrupted');
  const id = store.jobs[0].jobId;
  await store.resumeInterrupted();
  await vi.waitFor(() => expect(store.jobs[0].stage).toBe('completed'));
  expect(store.jobs).toHaveLength(1);
  expect(store.jobs[0].jobId).toBe(id);
  expect(apply.mock.calls[1][0].upsert).toEqual([expect.objectContaining({ jobId: id })]);
});

it('keeps the order and unrelated job references stable when progress changes in a 10k queue', async () => {
  vi.useFakeTimers();
  try {
    let progress!: (event: { payload: { jobId: string; percent: number; stage: string } }) => void;
    vi.mocked(listen).mockImplementation(async (_event, handler) => {
      progress = handler as typeof progress;
      return vi.fn<() => void>();
    });
    vi.mocked(invoke).mockImplementation((command) =>
      command === 'download_track' ? new Promise(() => {}) : Promise.resolve(),
    );
    const store = new DownloadStore();
    store.jobs = Array.from({ length: 10000 }, (_, i) => ({
      jobId: `old-${i}`,
      title: track.title,
      track,
      stage: 'interrupted',
      percent: null,
    }));
    void store.start(track, false);
    await vi.advanceTimersByTimeAsync(0);
    const ids = store.jobIds,
      untouched = store.getJob('old-9999'),
      active = ids.at(-1)!;
    for (let i = 0; i < 1000; i++)
      progress({ payload: { jobId: active, percent: i / 10, stage: 'downloading' } });
    await vi.advanceTimersByTimeAsync(200);
    expect(store.jobIds).toBe(ids);
    expect(store.getJob('old-9999')).toBe(untouched);
    expect(store.getJob(active).percent).toBe(99.9);
    expect(store.activeCount).toBe(1);
    expect(store.hasInterrupted).toBe(true);
  } finally {
    vi.useRealTimers();
  }
});
it('never prunes recovered work when a new transfer completes', async () => {
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === 'download_track' ? { ...track, downloaded: true } : undefined,
  );
  const store = new DownloadStore();
  store.jobs = Array.from({ length: 10000 }, (_, i) => ({
    jobId: `recovered-${i}`,
    title: track.title,
    track,
    stage: 'interrupted',
    percent: null,
  }));
  const ids = store.jobIds;
  await store.start(track, false);
  expect(store.jobIds).toHaveLength(10001);
  expect(store.jobIds.slice(0, 10000)).toEqual(ids);
  expect(store.hasInterrupted).toBe(true);
  expect(store.getJob(store.jobIds.at(-1)!).stage).toBe('completed');
});
it('stops admitting a selection undone while the history refresh is pending', async () => {
  const store = new DownloadStore();
  const group = crypto.randomUUID();
  const pending = Promise.withResolvers<void>();
  const batch = vi.spyOn(library, 'batch').mockResolvedValue({ changeId: group, tracks: [] });
  const refresh = vi.spyOn(undo, 'refresh').mockReturnValue(pending.promise);
  try {
    const selection = store.startSelection([track]);
    await vi.waitFor(() => expect(refresh).toHaveBeenCalled());
    await store.undoSelection(group, async () => {});
    pending.resolve();
    await selection;
    expect(store.jobs).toEqual([]);
  } finally {
    pending.resolve();
    batch.mockRestore();
    refresh.mockRestore();
  }
});

it('starts a selection under one durable Undo group and removes its completed rows on Undo', async () => {
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === 'track_batch')
      return {
        changeId: '12345678-1234-1234-1234-123456789abc',
        tracks: (args as { tracks: Track[] }).tracks.map((track) => ({
          ...track,
          inLibrary: true,
        })),
      };
    if (command === 'download_track')
      return { ...(args as any).metadataSnapshot, downloaded: true };
    return [];
  });
  const store = new DownloadStore();
  const other = { ...track, id: 'youtube:abcdefghij0', youtubeId: 'abcdefghij0' };
  library.remember({ ...other, downloaded: false });
  vi.useFakeTimers();
  try {
    const selection = store.startSelection([track, other]);
    await vi.advanceTimersByTimeAsync(5001);
    await selection;
    expect(store.activeCount).toBe(0);
  } finally {
    vi.useRealTimers();
  }
  expect(store.jobs).toHaveLength(2);
  expect(vi.mocked(invoke).mock.calls.filter(([c]) => c === 'track_batch')).toHaveLength(1);
  const transfers = vi.mocked(invoke).mock.calls.filter(([c]) => c === 'download_track');
  expect(transfers).toHaveLength(2);
  expect(
    transfers.every(
      ([, args]) => (args as any).undoGroupId === '12345678-1234-1234-1234-123456789abc',
    ),
  ).toBe(true);
  await store.undoSelection('12345678-1234-1234-1234-123456789abc', async () => {});
  expect(store.jobs).toHaveLength(0);
});
it('resumes recovered jobs with grouped writes and yields between batches', async () => {
  vi.mocked(listen).mockResolvedValue(vi.fn());
  vi.mocked(invoke).mockImplementation(() => new Promise(() => {}));
  const saved = Array.from({ length: 1000 }, (_, i) => ({
    jobId: `old-${i}`,
    track: {
      ...track,
      id: `youtube:${String(i).padStart(11, '0')}`,
      youtubeId: String(i).padStart(11, '0'),
    },
    title: track.title,
    stage: 'interrupted',
    percent: null,
  }));
  const apply = vi.fn().mockResolvedValue(undefined);
  const store = new DownloadStore({ read: async () => saved, apply });
  await store.resumeInterrupted();
  expect(store.jobs).toHaveLength(1000);
  expect(store.activeCount).toBe(1000);
  expect(apply.mock.calls.length).toBeLessThanOrEqual(12);
  expect(apply.mock.calls.some(([changes]) => changes.upsert.length === 100)).toBe(true);
});
it('loads persisted download groups before undoing their plan after restart', async () => {
  const group = '12345678-1234-1234-1234-123456789abc';
  const apply = vi.fn().mockResolvedValue(undefined);
  const store = new DownloadStore({
    read: async () => [
      {
        jobId: 'restored',
        track,
        title: track.title,
        stage: 'interrupted',
        percent: null,
        undoGroupId: group,
      },
    ],
    apply,
  });
  await expect(store.undoSelection(group, async () => {
    store.clearHistory();
    store.retry('restored');
    throw new Error('Stale undo');
  })).rejects.toThrow('Stale undo');
  expect(store.jobs[0].stage).toBe('interrupted');
  expect(apply).toHaveBeenLastCalledWith({
    upsert: [expect.objectContaining({ jobId: 'restored', stage: 'interrupted' })],
    remove: [],
  });
  await store.undoSelection(group, async () => {});
  expect(store.jobs).toEqual([]);
  expect(apply).toHaveBeenCalledWith({ upsert: [], remove: ['restored'] });
  expect(invoke).not.toHaveBeenCalled();
});

it('finishes a transfer even when listener cleanup throws', async () => {
  const stop = vi.fn(() => { throw new Error('Listener already gone'); });
  vi.mocked(listen).mockResolvedValueOnce(stop);
  vi.mocked(invoke).mockResolvedValue({ ...track, downloaded: true, inLibrary: true });
  const store = new DownloadStore();
  await store.start(track);
  expect(stop).toHaveBeenCalledOnce();
  expect(store.jobs[0].stage).toBe('completed');
});
