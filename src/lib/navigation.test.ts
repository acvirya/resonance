import { expect, it } from 'vitest';
import { isNavigationActive } from './navigation';

it('keeps Library selected throughout its categories and nested playlist details', () => {
  for (const path of [
    '/library',
    '/collections',
    '/favorites/',
    '/recent',
    '/playlists/mix',
    '/downloads',
  ]) {
    expect(isNavigationActive(path, '/library')).toBe(true);
    expect(isNavigationActive(path, '/')).toBe(false);
  }
});

it('matches route boundaries without treating unrelated paths as children', () => {
  expect(isNavigationActive('/', '/')).toBe(true);
  expect(isNavigationActive('/explore/', '/explore')).toBe(true);
  expect(isNavigationActive('/playlists-old', '/library')).toBe(false);
  expect(isNavigationActive('/settings-other', '/settings')).toBe(false);
  expect(isNavigationActive('/settings', '/library')).toBe(false);
});
