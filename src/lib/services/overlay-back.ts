const overlays: (() => void)[] = [];

export function registerOverlayBack(dismiss: () => void): () => void {
  overlays.push(dismiss);
  return () => {
    const index = overlays.lastIndexOf(dismiss);
    if (index >= 0) overlays.splice(index, 1);
  };
}

export function dismissTopOverlay(): boolean {
  const dismiss = overlays.at(-1);
  if (!dismiss) return false;
  dismiss();
  return true;
}

// Exiting surfaces remain in the DOM until the animation ends, but must stop consuming Back.
export function overlayBack(surface: HTMLElement, dismiss: () => void) {
  let release = registerOverlayBack(dismiss);
  function resume() {
    release();
    release = registerOverlayBack(dismiss);
  }
  const suspend = () => release();
  surface.addEventListener('introstart', resume);
  surface.addEventListener('outrostart', suspend);
  return {
    destroy() {
      surface.removeEventListener('introstart', resume);
      surface.removeEventListener('outrostart', suspend);
      release();
    },
  };
}
