import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const casesFile = fileURLToPath(
  new URL('../tests/fixtures/metadata-benchmark.json', import.meta.url),
);
const legacyScalarFields = [
  'title',
  'versionLabel',
  'album',
  'releaseType',
  'releaseYear',
  'isCover',
  'isInstrumental',
];
const normalize = (text) =>
  text
    .normalize('NFKC')
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim();
const valueKey = (value) =>
  typeof value === 'string'
    ? value.normalize('NFKC').toLowerCase().replace(/\s+/gu, ' ').trim()
    : (value ?? null);
const ratio = (hit, total) => (total ? hit / total : null);

function index(rows) {
  const files = new Map();
  for (const row of rows) {
    if (!/^[A-Za-z0-9_-]{11}$/.test(row.youtubeId) || files.has(row.youtubeId)) {
      throw Error(`Invalid or duplicate YouTube ID: ${row.youtubeId}`);
    }
    files.set(row.youtubeId, row);
  }
  return files;
}

function artistCounts(expected, predicted, compareRoles, complete) {
  const remaining = new Set(expected);
  const unexpected = [];
  let correct = 0;
  for (const artist of predicted ?? []) {
    const known = expected.find((item) =>
      [item.name, ...(item.aliases ?? [])].map(normalize).includes(normalize(artist.name)),
    );
    if (remaining.has(known) && (!compareRoles || known.role === artist.role)) {
      remaining.delete(known);
      correct++;
    } else if (known || complete) {
      unexpected.push(compareRoles ? `${artist.name} (${artist.role})` : artist.name);
    }
  }
  return {
    correct,
    unexpected,
    missing: [...remaining].map(({ name, role }) => (compareRoles ? `${name} (${role})` : name)),
  };
}

export function score(cases, rows) {
  const predictions = index(rows);
  const videoOnly = rows.some((row) => row.videoOnly);
  if (videoOnly && rows.some((row) => !row.videoOnly))
    throw Error('Score video-only and historical predictions separately');
  const scalarFields = videoOnly ? ['title'] : legacyScalarFields;
  const fields = Object.fromEntries(
    scalarFields.map((key) => [
      key,
      { correct: 0, submitted: 0, correctSubmitted: 0, annotated: 0 },
    ]),
  );
  const artistModes = videoOnly ? ['artists'] : ['artists', 'artistRoles'];
  const artists = Object.fromEntries(
    artistModes.map((mode) => [mode, { correct: 0, submitted: 0, annotated: 0 }]),
  );
  const casesById = index(cases);
  for (const id of predictions.keys()) {
    if (!casesById.has(id)) throw Error(`Prediction has no annotation: ${id}`);
  }
  const errors = [];
  for (const { youtubeId, expected } of casesById.values()) {
    const prediction = predictions.get(youtubeId);
    const extracted = prediction?.fields;
    const actual =
      videoOnly && extracted
        ? { ...extracted, title: extracted.titles?.[0]?.name ?? extracted.title }
        : (extracted ?? {});
    const misses = {};
    for (const key of scalarFields) {
      if (expected[key] === undefined) continue;
      const stats = fields[key];
      stats.annotated++;
      if (actual[key] != null) stats.submitted++;
      if (valueKey(actual[key]) === valueKey(expected[key])) {
        stats.correct++;
        if (actual[key] != null) stats.correctSubmitted++;
      } else {
        misses[key] = { expected: expected[key], actual: actual[key] ?? null };
      }
    }
    if (expected.artists) {
      for (const mode of artistModes) {
        const { correct, unexpected, missing } = artistCounts(
          expected.artists,
          actual.artists,
          mode === 'artistRoles',
          expected.artistRosterComplete !== false,
        );
        artists[mode].correct += correct;
        artists[mode].submitted += correct + unexpected.length;
        artists[mode].annotated += expected.artists.length;
        if (missing.length || unexpected.length) misses[mode] = { missing, unexpected };
      }
    }
    if (!prediction?.fields || Object.keys(misses).length) {
      errors.push({
        youtubeId,
        ...(prediction?.fields ? {} : { extractionError: prediction?.error ?? 'Missing result' }),
        misses,
      });
    }
  }
  return {
    cases: cases.length,
    completed: rows.filter((row) => row.fields).length,
    fields: Object.fromEntries(
      Object.entries(fields).map(([key, { correctSubmitted, ...stats }]) => [
        key,
        {
          ...stats,
          accuracy: ratio(stats.correct, stats.annotated),
          coverage: ratio(stats.submitted, stats.annotated),
          accuracyWhenSubmitted: ratio(correctSubmitted, stats.submitted),
        },
      ]),
    ),
    ...Object.fromEntries(
      artistModes.map((mode) => {
        const stats = artists[mode];
        return [
          mode,
          {
            ...stats,
            precision: ratio(stats.correct, stats.submitted),
            recall: ratio(stats.correct, stats.annotated),
          },
        ];
      }),
    ),
    errors,
  };
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const [, , predictionsFile, annotationsFile = casesFile] = process.argv;
  if (!predictionsFile)
    throw Error('Usage: node tools/metadata-benchmark.mjs predictions.json [annotations.json]');
  const read = (path) => JSON.parse(readFileSync(path, 'utf8'));
  console.log(JSON.stringify(score(read(annotationsFile), read(predictionsFile)), null, 2));
}
