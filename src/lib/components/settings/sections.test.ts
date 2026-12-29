import { describe, expect, it } from 'vitest';
import { searchSettings, settingsSections } from './sections';

const desktop = { desktop: true, native: true, extractor: true };

describe('Settings search', () => {
  it('matches keywords across the category and the control', () => {
    const matches = searchSettings('  SYNC   cloud ', settingsSections, desktop);
    expect(matches.map(result => result.target)).toEqual(['sync']);
  });

  it('excludes desktop and extraction controls on mobile', () => {
    const mobile = { ...desktop, desktop: false, extractor: false };
    expect(searchSettings('gpu', settingsSections, mobile)).toEqual([]);
    expect(searchSettings('tray', settingsSections, mobile)).toEqual([]);
    expect(searchSettings('offline recommendations', settingsSections, mobile)).toHaveLength(1);
  });
});
