/** Keep DOM size proportional to the viewport, even after a dataset shrinks. */
export function virtualRange(
  count: number,
  scrollTop: number,
  height: number,
  rowHeight: number,
  overscan = 4,
) {
  const total = count * rowHeight;
  const viewport = Math.max(0, height);
  const top = Math.min(Math.max(0, scrollTop), Math.max(0, total - viewport));
  const first = Math.min(Math.floor(top / rowHeight), Math.max(0, count - 1));
  const endVisible = Math.max(first + 1, Math.ceil((top + viewport) / rowHeight));
  const start = Math.max(0, first - overscan);
  const end = Math.min(count, endVisible + overscan);
  return { start, end, offset: start * rowHeight, total };
}
