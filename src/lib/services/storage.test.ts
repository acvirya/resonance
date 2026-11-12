import { describe, expect, it } from 'vitest';
import { fuzzyMatch, isStringList, readSaved, save } from './storage';

describe('saved state and fuzzy matching', () => {
  it('recovers from malformed and wrong-shaped persisted data', () => {
    localStorage.setItem('resonance.v1.folders', '{bad');
    expect(readSaved('folders', [], isStringList)).toEqual([]);
    save('folders', [42]);
    expect(readSaved('folders', [], isStringList)).toEqual([]);
    save('folders', ['/music']);
    expect(readSaved('folders', [], isStringList)).toEqual(['/music']);
  });
  it('handles accents, subsequences, and words across metadata', () => {
    expect(fuzzyMatch('bync halo', 'Beyoncé Halo')).toBe(true);
    expect(fuzzyMatch('xyz', 'Beyoncé Halo')).toBe(false);
    expect(fuzzyMatch('', 'Any')).toBe(true);
  });
});
