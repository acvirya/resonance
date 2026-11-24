import { describe, expect, it } from 'vitest';
import { isStringList, readSaved, save } from './storage';

describe('saved state', () => {
  it('recovers from malformed and wrong-shaped persisted data', () => {
    localStorage.setItem('resonance.v1.folders', '{bad');
    expect(readSaved('folders', [], isStringList)).toEqual([]);
    save('folders', [42]);
    expect(readSaved('folders', [], isStringList)).toEqual([]);
    save('folders', ['/music']);
    expect(readSaved('folders', [], isStringList)).toEqual(['/music']);
  });
});
