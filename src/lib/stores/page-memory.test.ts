import { beforeEach, expect, it, vi } from 'vitest';
import { PageMemory } from './page-memory.svelte';

beforeEach(() => sessionStorage.clear());
it('restores independent bounded view state without retaining catalogue rows', () => {
  const memory = new PageMemory();
  Object.assign(memory.get('/collections'), {
    search: 'Artist',
    scroll: 1200,
    sortKey: 'title:asc',
  });
  memory.get('/playlists/a').scroll = 200;
  memory.flush();
  const restored = new PageMemory();
  expect(restored.get('/collections').snapshot()).toMatchObject({
    search: 'Artist',
    scroll: 1200,
    sortKey: 'title:asc',
  });
  expect(restored.get('/playlists/a').scroll).toBe(200);
  expect(restored.get('/favorites').scroll).toBe(0);
  for (let i = 0; i < 101; i++) restored.get(`/playlists/${i}`);
  restored.flush();
  expect(JSON.parse(sessionStorage.getItem('resonance.navigation.v1')!)).toHaveLength(100);
  expect(restored.get('/collections').search).toBe('');
});
it('restores valid pages after a corrupt entry', () => {
  sessionStorage.setItem('resonance.navigation.v1', JSON.stringify([null, ['/explore', { scroll: 50 }]]));
  expect(new PageMemory().get('/explore').scroll).toBe(50);
});

it('ignores corrupt state and keeps in-memory navigation usable when storage fails', () => {
  sessionStorage.setItem('resonance.navigation.v1', '{broken');
  const memory = new PageMemory();
  memory.get('/explore').search = 'Song';
  vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
    throw new Error('Quota');
  });
  expect(() => memory.flush()).not.toThrow();
  expect(memory.get('/explore').search).toBe('Song');
});

it('keeps saved navigation while ignoring retired pagination and offline preferences', () => {
  sessionStorage.setItem(
    'resonance.navigation.v1',
    JSON.stringify([
      ['collection:favorites', { search: 'Song', offlineOnly: true, offset: 200, scroll: 500 }],
    ]),
  );
  expect(new PageMemory().get('collection:favorites').snapshot()).toEqual({
    search: 'Song',
    scroll: 500,
    sortKey: '',
  });
});
