import { beforeEach, expect, it, vi } from 'vitest';
import { PageMemory } from './page-memory.svelte';

beforeEach(() => sessionStorage.clear());
it('restores independent bounded view state without retaining catalogue rows', () => {
  const memory = new PageMemory();
  Object.assign(memory.get('/collections'), {
    search: 'Artist',
    offset: 400,
    scroll: 1200,
    sortKey: 'title:asc',
  });
  memory.get('/playlists/a').offset = 200;
  memory.flush();
  const restored = new PageMemory();
  expect(restored.get('/collections').snapshot()).toMatchObject({
    search: 'Artist',
    offset: 400,
    scroll: 1200,
  });
  expect(restored.get('/playlists/a').offset).toBe(200);
  expect(restored.get('/favorites').offset).toBe(0);
  for (let i = 0; i < 101; i++) restored.get(`/playlists/${i}`);
  restored.flush();
  expect(JSON.parse(sessionStorage.getItem('resonance.navigation.v1')!)).toHaveLength(100);
  expect(restored.get('/collections').search).toBe('');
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

it('keeps saved navigation while ignoring the retired offline filter', () => {
  sessionStorage.setItem(
    'resonance.navigation.v1',
    JSON.stringify([['collection:favorites', { search: 'Song', offlineOnly: true, scroll: 500 }]]),
  );
  expect(new PageMemory().get('collection:favorites').snapshot()).toEqual({
    search: 'Song',
    scroll: 500,
    sortKey: '',
    offset: 0,
  });
});
