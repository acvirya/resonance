import { expect, it, vi } from 'vitest';
import { dismissTopOverlay, overlayBack, registerOverlayBack } from './overlay-back';

it('ignores an exiting surface and restores it if the animation reverses', () => {
  const surface = document.createElement('div');
  const dismiss = vi.fn();
  const binding = overlayBack(surface, dismiss);
  try {
    surface.dispatchEvent(new Event('outrostart'));
    expect(dismissTopOverlay()).toBe(false);
    surface.dispatchEvent(new Event('introstart'));
    expect(dismissTopOverlay()).toBe(true);
    expect(dismiss).toHaveBeenCalledOnce();
  } finally {
    binding.destroy();
  }
  expect(dismissTopOverlay()).toBe(false);
});

it('consumes Back for the top overlay before letting the page navigate', () => {
  const first = vi.fn();
  const second = vi.fn();
  const releaseFirst = registerOverlayBack(first);
  const releaseSecond = registerOverlayBack(second);
  try {
    expect(dismissTopOverlay()).toBe(true);
    expect(second).toHaveBeenCalledOnce();
    expect(first).not.toHaveBeenCalled();
    releaseSecond();
    expect(dismissTopOverlay()).toBe(true);
    expect(first).toHaveBeenCalledOnce();
    releaseFirst();
    expect(dismissTopOverlay()).toBe(false);
  } finally {
    releaseSecond();
    releaseFirst();
  }
});
