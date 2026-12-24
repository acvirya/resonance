import { beforeEach, expect, it, vi } from 'vitest';
import * as core from '@tauri-apps/api/core';
import { PlaylistStore } from './playlists.svelte';
import { undo } from './undo.svelte';
const track = { id: '1', title: 'One', source: 'local' as const, duration: 5 };
beforeEach(() => localStorage.clear());
it('persists playlist edits and prevents duplicate tracks', async () => {
  const store = new PlaylistStore();
  await expect(store.create(' ')).rejects.toThrow();
  const id = await store.create(' Road ');
  await store.changeTracks([track], 'playlist-add', id);
  await store.changeTracks([track], 'playlist-add', id);
  await store.rename(id, 'Travel');
  const restored = new PlaylistStore();
  restored.restore();
  expect(restored.items[0]).toMatchObject({ name: 'Travel', tracks: [track] });
  restored.replaceTrack({ ...track, title: 'Edited' });
  const edited = new PlaylistStore();
  edited.restore();
  expect(edited.items[0].tracks[0].title).toBe('Edited');
  await restored.changeTracks([track], 'playlist-remove', id);
  expect(restored.items[0].tracks).toEqual([]);
  restored.remove(id);
  expect(restored.items).toEqual([]);
});
it('keeps the playlist and Undo history intact when the local write fails', async () => {
  const store = new PlaylistStore();
  const previous = undo.entries;
  vi.spyOn(Storage.prototype, 'setItem').mockImplementationOnce(() => {
    throw new Error('Storage full');
  });
  await expect(store.changeTracks([track], 'playlist-add', undefined, 'Mix')).rejects.toThrow(
    'Storage full',
  );
  expect(store.items).toEqual([]);
  expect(undo.entries).toBe(previous);
});

it('persists pins and cover overrides, and toggles exact membership independently', async () => {
  const store = new PlaylistStore();
  const a = await store.create('A');
  const b = await store.create('B');
  await store.changeTracks([track], 'playlist-add', a);
  await store.changeTracks([track], 'playlist-add', b);
  await store.changeTracks([track], 'playlist-remove', a);
  expect(await store.containingPlaylists([track])).toEqual(new Set([b]));
  store.pin(b);
  store.setCover(b, { icon: 'heart', color: '#831843' });
  const restored = new PlaylistStore();
  restored.restore();
  expect(restored.items[1]).toMatchObject({
    pinned: true,
    cover: { icon: 'heart', color: '#831843' },
    tracks: [track],
  });
  expect(() => restored.setCover(b, { icon: 'bad', color: 'url(x)' })).toThrow();
  restored.setCover(b, null);
  expect(restored.items[1].cover).toBeNull();
});
it('intersects memberships across bounded batches and deduplicates the selection', async () => {
  vi.spyOn(core, 'isTauri').mockReturnValue(true);
  const invoke = vi.spyOn(core, 'invoke').mockImplementation(async (_command, args) => {
    const ids = (args as { youtubeIds: string[] }).youtubeIds;
    return Object.fromEntries(ids.map((id) => [id, id === 'id-404' ? ['b'] : ['a', 'b']]));
  });
  const store = new PlaylistStore();
  const selected = Array.from({ length: 405 }, (_, i) => ({ ...track, youtubeId: `id-${i}` }));
  expect(await store.containingPlaylists([...selected, selected[0]])).toEqual(new Set(['b']));
  expect(
    invoke.mock.calls.map(([, args]) => (args as { youtubeIds: string[] }).youtubeIds.length),
  ).toEqual([200, 200, 5]);
});
