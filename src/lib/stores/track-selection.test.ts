import { expect, it } from 'vitest';
import { clearTrackSelectionOutside, TrackSelection } from './track-selection.svelte';

it('replaces the keyboard range as it moves toward or across the original anchor', () => {
  const selection = new TrackSelection();
  const order = ['a', 'b', 'c', 'd'];
  selection.selectOnly('b');
  for (const [from, to, expected] of [
    [1, 2, ['b', 'c']],
    [2, 3, ['b', 'c', 'd']],
    [3, 2, ['b', 'c']],
    [2, 1, ['b']],
    [1, 0, ['a', 'b']],
  ] as const) {
    selection.extend(order, from, to);
    expect([...selection.ids]).toEqual(expected);
  }
});

it('shares one selection across lists and clears it outside selection controls', () => {
  const first = new TrackSelection();
  const second = new TrackSelection();
  const region = document.createElement('div');
  const menu = document.createElement('div');
  const outside = document.createElement('button');
  menu.dataset.trackSelectionMenu = '';
  const registration = second.region(region);
  document.body.append(region, menu, outside);
  document.addEventListener('pointerdown', clearTrackSelectionOutside, true);
  try {
    first.selectOnly('a');
    second.selectOnly('b');
    expect(first.active).toBe(false);
    expect(first.has('a')).toBe(false);
    for (const target of [region, menu]) {
      target.dispatchEvent(new Event('pointerdown', { bubbles: true }));
      expect(second.has('b')).toBe(true);
    }
    outside.dispatchEvent(new Event('pointerdown', { bubbles: true }));
    expect(second.active).toBe(false);
    expect(second.has('b')).toBe(false);
  } finally {
    second.clear();
    document.removeEventListener('pointerdown', clearTrackSelectionOutside, true);
    registration.destroy();
    for (const node of [region, menu, outside]) node.remove();
  }
});

it('replaces the whole selection and anchors the next range to the clicked row', () => {
  const selection = new TrackSelection();
  const order = ['a', 'b', 'c', 'd', 'e'];
  selection.all(['b', 'e']);
  selection.selectOnly('c');
  selection.selectOnly('c');
  expect(selection.active).toBe(true);
  expect([...selection.ids]).toEqual(['c']);
  selection.select('a', order, true);
  expect([...selection.ids]).toEqual(['a', 'b', 'c']);
});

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

it('includes an explicit selection once and uses it as the range anchor', () => {
  const selection = new TrackSelection();
  const order = ['a', 'b', 'c', 'd'];
  selection.include('missing', order);
  expect(selection.active).toBe(false);
  selection.include('b', order);
  selection.include('b', order);
  expect(selection.active).toBe(true);
  expect([...selection.ids]).toEqual(['b']);
  selection.select('d', order, true);
  expect([...selection.ids]).toEqual(['b', 'c', 'd']);
});

it('adds every crossed row without clearing earlier selections or toggling revisited rows', () => {
  const selection = new TrackSelection();
  const order = ['a', 'b', 'c', 'd', 'e', 'f'];
  selection.include('a', order);
  selection.includeRange(order, 4, 2);
  selection.includeRange(order, 2, 3);
  selection.includeRange(order, 3, 10);
  expect([...selection.ids].sort()).toEqual(['a', 'c', 'd', 'e']);
  selection.select('f', order, true);
  expect([...selection.ids]).toEqual(['d', 'e', 'f']);
});

it('selects the entire query without storing IDs and supports individual exclusions', () => {
  const selection = new TrackSelection();
  selection.selectOnly('first');
  selection.selectAllResults();
  expect(selection.ids.size).toBe(0);
  expect(selection.count(100_000)).toBe(100_000);
  expect(selection.has('never-loaded')).toBe(true);
  selection.select('first', ['first']);
  expect(selection.has('first')).toBe(false);
  expect(selection.count(100_000)).toBe(99_999);
  selection.all(['first']);
  expect(selection.has('first')).toBe(true);
  selection.select('first', ['first']);
  selection.selectAllResults();
  expect(selection.has('first')).toBe(true);
  selection.all(['third', 'fourth'], true);
  expect(selection.count(100_000)).toBe(2);
  expect(selection.has('never-loaded')).toBe(false);
  expect(selection.has('third')).toBe(true);
  selection.selectAllResults();
  selection.clear();
  expect(selection.count(100_000)).toBe(0);
});
