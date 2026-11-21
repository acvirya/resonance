import { strict as assert } from 'node:assert';
import { test } from 'node:test';
import { score } from './metadata-benchmark.mjs';

const target = 'abcdefghijk';
const other = 'lmnopqrstuv';

test('scores only title and artist identity for video-only extraction', () => {
  const cases = [
    {
      youtubeId: target,
      expected: {
        title: 'Original title',
        album: 'Original release',
        artists: [{ name: 'Performer', role: 'vocal' }],
      },
    },
  ];
  const report = score(cases, [
    {
      youtubeId: target,
      videoOnly: true,
      fields: { title: 'Original title', artists: [{ name: 'Performer', role: 'credited' }] },
    },
  ]);
  assert.equal(report.fields.title.accuracy, 1);
  assert.equal(report.artists.recall, 1);
  assert.equal(report.fields.album, undefined);
  assert.equal(report.artistRoles, undefined);
  assert.deepEqual(report.errors, []);
});

test('scores aliases and roles independently and separates coverage from accuracy', () => {
  const cases = [
    {
      youtubeId: target,
      expected: {
        artists: [{ name: '音乃瀬奏', aliases: ['Kanade Otonose'], role: 'vocal' }],
        album: 'Single A',
        isCover: true,
        releaseYear: 2025,
      },
    },
    { youtubeId: other, expected: { releaseYear: 2024, isCover: false } },
  ];
  const predictions = [
    {
      youtubeId: target,
      fields: {
        artists: [
          { name: 'Kanade Otonose', role: 'credited' },
          { name: 'Original singer', role: 'vocal' },
        ],
        releaseYear: 2025,
        album: 'Album B',
        isCover: false,
      },
    },
    { youtubeId: other, error: 'Unable to fetch' },
  ];
  const report = score(cases, predictions);
  assert.equal(report.completed, 1);
  assert.equal(report.artists.precision, 0.5);
  assert.equal(report.artists.recall, 1);
  assert.equal(report.artistRoles.recall, 0);
  assert.equal(report.fields.releaseYear.coverage, 0.5);
  assert.equal(report.fields.releaseYear.accuracy, 0.5);
  assert.equal(report.fields.releaseYear.accuracyWhenSubmitted, 1);
  assert.equal(report.fields.isCover.coverage, 0.5);
  assert.equal(report.errors[1].extractionError, 'Unable to fetch');
});

test('unannotated credits on a partial roster do not become false positives', () => {
  const cases = [
    {
      youtubeId: target,
      expected: {
        artists: [{ name: 'Featured', role: 'credited' }],
        artistRosterComplete: false,
      },
    },
  ];
  const report = score(cases, [
    {
      youtubeId: target,
      fields: {
        artists: [
          { name: 'Featured', role: 'credited' },
          { name: 'Primary', role: 'vocal' },
        ],
      },
    },
  ]);
  assert.equal(report.artistRoles.precision, 1);
  assert.equal(report.artistRoles.recall, 1);
  assert.throws(() => score(cases, [{ youtubeId: other }]), /no annotation/);
  assert.throws(() => score(cases, [{ youtubeId: target }, { youtubeId: target }]), /duplicate/);
});

test('preserves title punctuation and scores an explicitly absent field', () => {
  const cases = [
    { youtubeId: target, expected: { title: 'キラメキライダー☆', versionLabel: null } },
  ];
  const report = score(cases, [{ youtubeId: target, fields: { title: 'キラメキライダー' } }]);
  assert.equal(report.fields.title.accuracy, 0);
  assert.equal(report.fields.versionLabel.accuracy, 1);
  assert.equal(report.fields.versionLabel.coverage, 0);
  assert.equal(report.fields.versionLabel.accuracyWhenSubmitted, null);
});
