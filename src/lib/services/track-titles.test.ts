import { describe, expect, it } from 'vitest';
import type { Track } from '$lib/types/music';
import { createMetadataDraft, changedMetadata } from './metadata-fields';
import { trackTitle } from './track-titles';

const track: Track = {
  id: 'youtube:abcdefghijk',
  youtubeId: 'abcdefghijk',
  source: 'youtube',
  title: 'Catalog title',
  duration: 240,
  metadata: {
    source: { title: 'Catalog title', artist: null, album: null },
    manual: { title: false, artist: false, album: false },
    ai: {
      extractionId: 'fixture',
      proposal: {
        videoOnly: true,
        uncertain: false,
        evidence: {},
        sources: [],
        fields: {
          title: 'Catalog title',
          titles: [
            { textLanguage: 'Japanese', name: '夏色カメラロール - Natsuiro Camera Roll' },
            { textLanguage: 'English', name: 'Summer-Colored Camera Roll' },
          ],
          alternativeTitles: [],
          versionLabel: null,
          artists: null,
          artistGroups: null,
          album: null,
          alternativeAlbumTitles: [],
          releaseYear: null,
          isCover: null,
          isInstrumental: null,
        },
      },
    },
  },
};

describe('localized track titles', () => {
  it('uses preferred, fallback, and catalogue titles in order', () => {
    expect(trackTitle(track, ' Japanese ', 'english')).toContain('Natsuiro');
    expect(trackTitle(track, 'latin', 'english')).toBe('Summer-Colored Camera Roll');
    expect(trackTitle(track, 'latin', 'korean')).toBe(track.title);
    expect(trackTitle(track, 'original', 'english')).toBe(track.title);
    expect(trackTitle(track, 'unknown', 'english')).toBe(track.title);
    expect(trackTitle({ ...track, metadata: undefined }, 'japanese', 'english')).toBe(track.title);
  });

  it('honors personal titles, including removal of all AI variants', () => {
    const customized = structuredClone(track);
    customized.title = 'My title';
    customized.metadata!.manual.title = true;
    expect(trackTitle(customized, 'japanese', 'english')).toBe('My title');
    customized.metadata!.overrides = {
      titles: [{ textLanguage: 'english', name: 'Personal alias' }],
    };
    expect(trackTitle(customized, 'japanese', 'english')).toBe('Personal alias');
    customized.metadata!.overrides.titles = [];
    expect(trackTitle(customized, 'japanese', 'english')).toBe('My title');
  });

  it('serializes edited variants and context, and marks an unspecified language unknown', () => {
    const fields = track.metadata!.ai!.proposal.fields;
    const draft = createMetadataDraft(fields);
    expect(changedMetadata(draft, fields)).toEqual({});
    draft.titles = [{ name: ' Alias ', textLanguage: ' ' }];
    draft.contextDescription = ' A live performance. ';
    expect(changedMetadata(draft, fields)).toEqual({
      titles: [{ textLanguage: 'unknown', name: 'Alias' }],
      contextDescription: 'A live performance.',
    });
  });
});
