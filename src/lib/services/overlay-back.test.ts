import { expect, it, vi } from 'vitest';
import { dismissTopOverlay, registerOverlayBack } from './overlay-back';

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
