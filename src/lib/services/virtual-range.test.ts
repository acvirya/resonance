import { expect, it } from 'vitest';
import { virtualRange } from './virtual-range';

it('bounds mounted rows for 20,000 records at the beginning, middle and end', () => {
  for (const scroll of [0, 640_000, 1_280_000]) {
    const range = virtualRange(20_000, scroll, 480, 64);
    expect(range.end - range.start).toBeLessThanOrEqual(16);
    expect(range.offset).toBe(range.start * 64);
    expect(range.total).toBe(1_280_000);
  }
  expect(virtualRange(20_000, 1_280_000, 480, 64).end).toBe(20_000);
});
it('clamps stale scroll positions after filtering, including empty results', () => {
  expect(virtualRange(2, 640_000, 480, 64)).toEqual({ start: 0, end: 2, offset: 0, total: 128 });
  expect(virtualRange(0, 640_000, 480, 64)).toEqual({ start: 0, end: 0, offset: 0, total: 0 });
});

it('includes both partially visible rows before adding overscan', () => {
  expect(virtualRange(100, 64.5, 128, 64, 0)).toMatchObject({ start: 1, end: 4 });
  expect(virtualRange(100, 64, 128, 64, 0)).toMatchObject({ start: 1, end: 3 });
  expect(virtualRange(100, 64.5, 128, 64, 1)).toMatchObject({ start: 0, end: 5 });
});
