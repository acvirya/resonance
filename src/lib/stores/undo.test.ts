import { beforeEach, expect, it, vi } from 'vitest';
import { UndoStore } from './undo.svelte';
import { undo } from './undo.svelte';
import { PreferencesStore } from './preferences.svelte';
import { PlaylistStore } from './playlists.svelte';

beforeEach(() => {
  localStorage.clear();
  undo.entries = [];
});
it('undoes commands in reverse order, excludes new history during undo, and serializes clicks', async () => {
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
  const id = playlists.create('Original');
  playlists.rename(id, 'New');
  playlists.remove(id);
  await undo.undo();
  expect(playlists.items[0].name).toBe('New');
  await undo.undo();
  expect(playlists.items[0].name).toBe('Original');
  await undo.undo();
  expect(playlists.items).toEqual([]);
});
