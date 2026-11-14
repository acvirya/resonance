import { expect, it } from 'vitest';
import { TrackSelection } from './track-selection.svelte';
it('supports disjoint toggles and inclusive ranges in either direction', () => {
  const s = new TrackSelection(),
    order = ['a', 'b', 'c', 'd', 'e'];
  s.select('b', order);
  s.select('d', order);
  expect([...s.ids]).toEqual(['b', 'd']);
  s.select('a', order, true);
  expect([...s.ids]).toEqual(['a', 'b', 'c', 'd']);
  s.select('e', order, true, true);
  expect([...s.ids]).toEqual(['a', 'b', 'c', 'd', 'e']);
  s.clear();
  expect(s.active).toBe(false);
  expect(s.ids.size).toBe(0);
});
it('retains selected identities through refresh and drops items outside the result page', () => {
  const s = new TrackSelection();
  s.all(['a', 'b', 'c']);
  s.retain(['b', 'c', 'd']);
  expect([...s.ids]).toEqual(['b', 'c']);
  s.select('missing', ['b', 'c']);
  expect(s.ids.size).toBe(2);
});
