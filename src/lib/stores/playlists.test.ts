import { beforeEach, expect, it, vi } from 'vitest';
import * as core from '@tauri-apps/api/core';
import { PlaylistStore } from './playlists.svelte';
const track = { id: '1', title: 'One', source: 'local' as const, duration: 5 };
beforeEach(() => localStorage.clear());
it('persists playlist edits and prevents duplicate tracks', () => {
  const store = new PlaylistStore();
  expect(() => store.create(' ')).toThrow();
  const id = store.create(' Road ');
  store.add(id, track);
  store.add(id, track);
  store.rename(id, 'Travel');
  const restored = new PlaylistStore();
  restored.restore();
  expect(restored.items[0]).toMatchObject({ name: 'Travel', tracks: [track] });
  restored.replaceTrack({ ...track, title: 'Edited' });
  const edited = new PlaylistStore();
  edited.restore();
  expect(edited.items[0].tracks[0].title).toBe('Edited');
  restored.removeTrack(id, 0);
  expect(restored.items[0].tracks).toEqual([]);
  restored.remove(id);
  expect(restored.items).toEqual([]);
});
it('persists pins and cover overrides, and toggles exact membership independently', () => {
  const store = new PlaylistStore();
  const a = store.create('A'),
    b = store.create('B');
  store.toggleTrack(a, track);
  store.toggleTrack(b, track);
  store.toggleTrack(a, track);
  expect(store.contains(a, track)).toBe(false);
  expect(store.contains(b, track)).toBe(true);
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
it('retains each track membership and fetches large selections in bounded IPC batches', async () => {
  vi.spyOn(core, 'isTauri').mockReturnValue(true);
  const invoke = vi.spyOn(core, 'invoke').mockImplementation(async (command, args) => {
    if (command === 'playlist_memberships') return ['a'] as never;
    const ids = (args as { youtubeIds: string[] }).youtubeIds;
    return Object.fromEntries(ids.map((id) => [id, ['b']])) as never;
  });
  const store = new PlaylistStore();
  store.items = [
    { id: 'a', name: 'A', tracks: [] },
    { id: 'b', name: 'B', tracks: [] },
  ];
  const first = { ...track, youtubeId: 'first' };
  const second = { ...track, youtubeId: 'second' };
  await store.loadMembership(first);
  await store.loadMembership(second);
  expect(store.contains('a', first)).toBe(true);
  expect(store.contains('a', second)).toBe(true);
  invoke.mockClear();
  const selected = Array.from({ length: 405 }, (_, i) => ({ ...track, youtubeId: `id-${i}` }));
  await store.loadMembershipMany([...selected, selected[0]]);
  expect(
    invoke.mock.calls.map(([, args]) => (args as { youtubeIds: string[] }).youtubeIds.length),
  ).toEqual([200, 200, 5]);
  expect(selected.every((t) => store.contains('b', t))).toBe(true);
  expect(store.contains('a', first)).toBe(true);
});
