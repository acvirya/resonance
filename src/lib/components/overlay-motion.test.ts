import { expect, it, vi } from 'vitest';
import { backdropMotion, overlayMotion } from './overlay-motion';

const preference = vi.hoisted(() => ({ current: false }));
vi.mock('svelte/motion', () => ({ prefersReducedMotion: preference }));

it('uses the edge of each surface and keeps modals near their resting position', () => {
  expect(overlayMotion('drawer')).toMatchObject({ x: '100%', y: 0, opacity: 1 });
  expect(overlayMotion('sheet')).toMatchObject({ x: 0, y: '100%', opacity: 1 });
  expect(overlayMotion('player')).toMatchObject({ x: 0, y: '100%', opacity: 1 });
  expect(overlayMotion('modal')).toMatchObject({ x: 0, y: 12, opacity: 0 });
});

it('respects a change in the system motion preference on the next transition', () => {
  expect(overlayMotion('player').duration).toBeGreaterThan(0);
  expect(backdropMotion().duration).toBeGreaterThan(0);
  preference.current = true;
  for (const surface of ['modal', 'drawer', 'sheet', 'player'] as const) {
    expect(overlayMotion(surface).duration).toBe(0);
  }
  expect(backdropMotion().duration).toBe(0);
});
