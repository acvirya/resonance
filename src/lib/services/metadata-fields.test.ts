import { expect, test } from 'vitest';
import type { MetadataFields } from '$lib/types/metadata-ai';
import { changedMetadata, createMetadataDraft } from './metadata-fields';

const fields: MetadataFields = {
  titles: [{ name: 'Title', textLanguage: 'English' }],
  artists: ['Artist'],
  contextDescription: 'Video context',
};

test('sends changed titles, deduplicates names, and clears context explicitly', () => {
  const draft = createMetadataDraft(fields);
  expect(changedMetadata(draft, fields)).toEqual({});
  draft.titles = [{ name: ' Alias ', textLanguage: '' }];
  draft.artists = [{ name: ' A ' }, { name: 'A' }, { name: ' ' }];
  draft.contextDescription = ' ';
  expect(changedMetadata(draft, fields)).toEqual({
    titles: [{ name: 'Alias', textLanguage: 'unknown' }],
    artists: ['A'],
    contextDescription: null,
  });
  draft.artists = [];
  expect(changedMetadata(draft, fields).artists).toEqual([]);
});
