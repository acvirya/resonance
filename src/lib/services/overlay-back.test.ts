import { expect, it, vi } from 'vitest';
import { handleOverlayBack, registerOverlayBack } from './overlay-back';

it('consumes Back for the top overlay before letting the page navigate', () => {
  const first = vi.fn();
  const second = vi.fn();
  const releaseFirst = registerOverlayBack(first);
  const releaseSecond = registerOverlayBack(second);
  const back = () => {
    const event = new Event('resonance:back', { cancelable: true });
    handleOverlayBack(event);
    return event.defaultPrevented;
  };
  try {
    expect(back()).toBe(true);
    expect(second).toHaveBeenCalledOnce();
    expect(first).not.toHaveBeenCalled();
    releaseSecond();
    expect(back()).toBe(true);
    expect(first).toHaveBeenCalledOnce();
    releaseFirst();
    expect(back()).toBe(false);
  } finally {
    releaseSecond();
    releaseFirst();
  }
});
