import { prefersReducedMotion } from 'svelte/motion';
import { cubicInOut } from 'svelte/easing';

export function overlayMotion(surface: 'modal' | 'drawer' | 'sheet' | 'player') {
  const duration = prefersReducedMotion.current ? 0 : surface === 'modal' ? 180 : 240;
  return {
    x: surface === 'drawer' ? '100%' : 0,
    y: surface === 'modal' ? 12 : surface === 'drawer' ? 0 : '100%',
    opacity: surface === 'modal' ? 0 : 1,
    duration,
    easing: cubicInOut,
  };
}

export function backdropMotion() {
  return { duration: prefersReducedMotion.current ? 0 : 160 };
}
