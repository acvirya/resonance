import { expect, test } from 'vitest';
import type { MetadataProposal } from '$lib/types/metadata-ai';
import { changedMetadata, createMetadataDraft, metadataFieldStatus } from './metadata-fields';

const fields: MetadataProposal['fields'] = {
  title: 'Title',
  alternativeTitles: ['Alias'],
  versionLabel: null,
  artists: [{ name: 'Artist', aliases: ['Alias'], role: 'credited' }],
  artistGroups: null,
  album: null,
  alternativeAlbumTitles: [],
  releaseYear: null,
  isCover: false,
  isInstrumental: null,
};

test('sends only changed fields including clear operations and false flags', () => {
  const draft = createMetadataDraft(fields);
  expect(changedMetadata(draft, fields)).toEqual({});
  draft.artists = [];
  draft.alternativeTitles = '\n別名\n別名\r\n';
  draft.isCover = null;
  draft.isInstrumental = false;
  expect(changedMetadata(draft, fields)).toEqual({
    artists: null,
    alternativeTitles: ['別名'],
    isCover: null,
    isInstrumental: false,
  });
});

test('uses the recording match for legacy proposals and reads individual confidence where present', () => {
  const proposal = { fields, evidence: { title: [1], isCover: [1] }, sources: [], uncertain: true };
  expect(metadataFieldStatus(proposal, 'title')).toBe('Uncertain');
  const reviewed = { ...proposal, uncertainFields: ['isCover'] as ['isCover'] };
  expect(metadataFieldStatus(reviewed, 'title')).toBe('Matched');
  expect(metadataFieldStatus(reviewed, 'isCover')).toBe('Uncertain');
  expect(metadataFieldStatus(reviewed, 'releaseYear')).toBe('No evidence');
});
