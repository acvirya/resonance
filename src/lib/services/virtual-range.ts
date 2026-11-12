/** Keep DOM size proportional to the viewport, even after a dataset shrinks. */
export function virtualRange(
  count: number,
  scrollTop: number,
  height: number,
  rowHeight: number,
  overscan = 4,
) {
  const visible = Math.max(1, Math.ceil(Math.max(0, height) / rowHeight));
  const first = Math.min(
    Math.max(0, Math.floor(scrollTop / rowHeight)),
    Math.max(0, count - visible),
  );
  const start = Math.max(0, first - overscan);
  const end = Math.min(count, first + visible + overscan);
  return { start, end, offset: start * rowHeight, total: count * rowHeight };
}
