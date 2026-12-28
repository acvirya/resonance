import { expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { downloads } from '$lib/downloads/downloads.svelte';
import { library } from '$lib/stores/library.svelte';
import { toasts } from '$lib/stores/toasts.svelte';
import { restoreApplicationData } from './app-startup';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn(() => true) }));

it('waits for migration before download reconciliation and isolates startup view failures', async () => {
  library.ready = false;
  library.recentTracks = [];
  vi.mocked(isTauri).mockReturnValue(true);
  const recent = {
    id: 'youtube:abcdefghijk',
    youtubeId: 'abcdefghijk',
    source: 'youtube' as const,
    title: 'Played during startup',
    duration: 60,
  };
  let finishMigration!: (alreadyMigrated: boolean) => void;
  let finishRecent!: (page: { tracks: (typeof recent)[] }) => void;
  vi.mocked(invoke).mockImplementation((command) => {
    if (command === 'library_migration')
      return new Promise((resolve) => (finishMigration = resolve));
    if (command === 'playlist_catalogue') return Promise.reject(new Error('Playlist unavailable'));
    if (command === 'library_query') return new Promise((resolve) => (finishRecent = resolve));
    return Promise.resolve([]);
  });
  const reconcile = vi.spyOn(downloads, 'initialize').mockResolvedValue();
  const report = vi.spyOn(toasts, 'show').mockImplementation(() => {});
  try {
    const startup = restoreApplicationData();
    expect(reconcile).not.toHaveBeenCalled();
    expect(library.ready).toBe(false);
    finishMigration(true);
    await vi.waitFor(() => expect(finishRecent).toBeDefined());
    expect(library.ready).toBe(true);
    library.recentTracks = [recent];
    finishRecent({ tracks: [{ ...recent, title: 'Older snapshot' }] });
    expect(await startup).toBe(true);
    expect(library.recentTracks).toEqual([recent]);
    expect(report).toHaveBeenCalledWith(expect.stringContaining('Could not load playlists'));
    expect(reconcile).toHaveBeenCalledOnce();
    expect(invoke).toHaveBeenCalledWith('undo_history');
  } finally {
    vi.restoreAllMocks();
    vi.mocked(isTauri).mockReset();
    vi.mocked(invoke).mockReset();
    library.recentTracks = [];
  }
});

it('reports an incomplete migration while keeping the local library accessible', async () => {
  library.ready = false;
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(invoke).mockRejectedValueOnce(new Error('Disk full')).mockResolvedValue([]);
  vi.spyOn(downloads, 'initialize').mockResolvedValue();
  const report = vi.spyOn(toasts, 'show').mockImplementation(() => {});
  try {
    expect(await restoreApplicationData()).toBe(false);
    expect(library.ready).toBe(true);
    expect(report).toHaveBeenCalledWith(expect.stringContaining('migration is incomplete'));
  } finally {
    vi.restoreAllMocks();
    vi.mocked(invoke).mockReset();
  }
});
