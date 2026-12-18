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
