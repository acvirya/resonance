import { beforeEach, expect, it, vi } from 'vitest';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { UndoStore } from './undo.svelte';
import { undo } from './undo.svelte';
import { PreferencesStore } from './preferences.svelte';
import { PlaylistStore } from './playlists.svelte';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(), isTauri: vi.fn(() => false) }));

beforeEach(() => {
  localStorage.clear();
  undo.entries = [];
});
it('undoes commands in reverse order, excludes recursive commands, and serializes clicks', async () => {
  const history = new UndoStore();
  const calls: string[] = [];
  let release!: () => void;
  history.record('First', () => {
    calls.push('first');
  });
  history.record('Second', async () => {
    history.record('Accidental recursive command', () => {});
    await new Promise<void>((resolve) => {
      release = resolve;
    });
    calls.push('second');
  });
  const pending = history.undo();
  await history.undo();
  expect(history.entries).toHaveLength(2);
  release();
  await pending;
  await history.undo();
  expect(calls).toEqual(['second', 'first']);
  expect(history.latest).toBeUndefined();
});
it('keeps a new user command while the previous inverse is awaiting I/O', async () => {
  const history = new UndoStore();
  const pending = Promise.withResolvers<void>();
  const restore = vi.fn();
  history.record('Async change', () => pending.promise);
  const undoing = history.undo();
  history.record('Change settings', restore);
  await history.undo();
  expect(restore).not.toHaveBeenCalled();
  pending.resolve();
  await undoing;
  expect(history.latest?.label).toBe('Change settings');
  await history.undo();
  expect(restore).toHaveBeenCalledOnce();
  expect(history.latest).toBeUndefined();
});

it('retains a failed command for retry and bounds steps and age', async () => {
  const history = new UndoStore();
  for (let i = 0; i < 60; i++) history.record(String(i), () => {});
  expect(history.entries).toHaveLength(50);
  const action = vi.fn().mockRejectedValueOnce(new Error('Busy')).mockResolvedValue(undefined);
  history.record('Retryable', action);
  await history.undo();
  expect(history.latest?.label).toBe('Retryable');
  await history.undo();
  expect(action).toHaveBeenCalledTimes(2);
  history.entries = [
    { id: 'old', label: 'Expired', created: Date.now() - 86_400_001, undo: action },
  ];
  await history.undo();
  expect(action).toHaveBeenCalledTimes(2);
});
it('restores persisted preferences and playlist data, without recording playback', async () => {
  const preferences = new PreferencesStore();
  preferences.update({ cacheGB: 2 });
  await undo.undo();
  const restored = new PreferencesStore();
  restored.restore();
  expect(restored.value.cacheGB).toBe(5);
  const playlists = new PlaylistStore();
  const id = await playlists.create('Original');
  await playlists.rename(id, 'New');
  playlists.remove(id);
  await undo.undo();
  expect(playlists.items[0].name).toBe('New');
  await undo.undo();
  expect(playlists.items[0].name).toBe('Original');
  await undo.undo();
  expect(playlists.items).toEqual([]);
});

it('rechecks automatic downloads after native Undo even if a view fails to refresh', async () => {
  const history = new UndoStore();
  history.entries = [{ id: 'change', label: 'Remove from Collections', created: Date.now() }];
  const catalogue = await import('$lib/services/catalogue');
  const { downloads } = await import('$lib/downloads/downloads.svelte');
  const initialize = vi.spyOn(downloads, 'initialize').mockResolvedValue();
  const refresh = vi.spyOn(catalogue, 'refreshCatalogue').mockRejectedValue(new Error('Cache busy'));
  const scan = vi.spyOn(downloads, 'refreshAutomaticMembership').mockResolvedValue();
  vi.mocked(invoke).mockResolvedValueOnce({ membershipChanged: true });
  try {
    await history.undo();
    expect(invoke).toHaveBeenCalledWith('undo_change', { id: 'change' });
    expect(history.latest).toBeUndefined();
    expect(scan).toHaveBeenCalledWith({ resumeInterrupted: false });
  } finally {
    initialize.mockRestore();
    refresh.mockRestore();
    scan.mockRestore();
  }
});

it('keeps the newest native history and session changes when refreshes finish out of order', async () => {
  const history = new UndoStore();
  const native = { id: 'native', label: 'Remove from Collections', created: Date.now() };
  let finishOld!: (changes: (typeof native)[]) => void;
  vi.mocked(isTauri).mockReturnValue(true);
  vi.mocked(invoke)
    .mockImplementationOnce(() => new Promise((resolve) => (finishOld = resolve)))
    .mockResolvedValueOnce([native]);
  try {
    const old = history.refresh();
    const latest = history.refresh();
    history.record('Queue next', () => {});
    await latest;
    finishOld([]);
    await old;
    expect(history.entries.map((entry) => entry.label)).toEqual(
      expect.arrayContaining(['Queue next', native.label]),
    );
    expect(history.entries).toHaveLength(2);
  } finally {
    vi.mocked(isTauri).mockReturnValue(false);
  }
});

it('preserves both Undo stacks when the clock moves backwards', async () => {
  const history = new UndoStore();
  const now = Date.now();
  history.entries = [
    { id: 'a', label: 'Latest local', created: now - 2000, undo: vi.fn() },
    { id: 'b', label: 'Earlier local', created: now, undo: vi.fn() },
  ];
  vi.mocked(isTauri).mockReturnValueOnce(true);
  vi.mocked(invoke).mockResolvedValueOnce([
    { id: 'c', label: 'Latest native', created: now - 1000 },
    { id: 'd', label: 'Earlier native', created: now + 1000 },
  ]);
  await history.refresh();
  expect(history.entries.map(({ id }) => id)).toEqual(['c', 'd', 'a', 'b']);
});
