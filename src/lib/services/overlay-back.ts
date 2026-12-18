const overlays: (() => void)[] = [];

export function registerOverlayBack(dismiss: () => void): () => void {
  overlays.push(dismiss);
  return () => {
    const index = overlays.lastIndexOf(dismiss);
    if (index >= 0) overlays.splice(index, 1);
  };
}

/** Android dispatches this before it falls back to WebView history. */
export function handleOverlayBack(event: Event): void {
  const dismiss = overlays.at(-1);
  if (!dismiss) return;
  event.preventDefault();
  dismiss();
}
