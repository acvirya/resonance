import type { MetadataEdits, MetadataFields, MetadataProposal } from '$lib/types/metadata-ai';
import type { Track } from '$lib/types/music';

function emptyFields(): MetadataFields {
  return {
    title: null,
    alternativeTitles: [],
    versionLabel: null,
    artists: null,
    artistGroups: null,
    album: null,
    releaseType: null,
    alternativeAlbumTitles: [],
    releaseYear: null,
    isCover: null,
    isInstrumental: null,
  };
}

export function catalogueFields(track: Track): MetadataFields {
  const { metadata } = track;
  const saved = {
    ...emptyFields(),
    ...metadata?.ai?.proposal.fields,
    ...metadata?.overrides,
  };
  if (!saved.artists?.length || (metadata?.manual.artist && !metadata.overrides?.artists)) {
    saved.artists = track.artist ? [{ name: track.artist, aliases: [], role: 'credited' }] : null;
  }
  return { ...saved, title: track.title, album: track.album || null };
}

const lines = (text: string) => [
  ...new Set(
    text
      .split('\n')
      .map((item) => item.trim())
      .filter(Boolean),
  ),
];
const textOrNull = (value: string) => value.trim() || null;
const textLines = (values: string[] | null) => values?.join('\n') ?? '';

export function createMetadataDraft(fields: MetadataFields) {
  return {
    title: fields.title ?? '',
    titles: fields.titles?.map((title) => ({ ...title })) ?? [],
    contextDescription: fields.contextDescription ?? '',
    alternativeTitles: textLines(fields.alternativeTitles),
    versionLabel: fields.versionLabel ?? '',
    artists: fields.artists?.length
      ? fields.artists.map((artist) => ({ ...artist, aliases: textLines(artist.aliases) }))
      : [{ name: '', aliases: '', role: 'credited' as const }],
    artistGroups: textLines(fields.artistGroups),
    album: fields.album ?? '',
    releaseType: fields.releaseType ?? null,
    alternativeAlbumTitles: textLines(fields.alternativeAlbumTitles),
    releaseYear: fields.releaseYear ?? undefined,
    isCover: fields.isCover,
    isInstrumental: fields.isInstrumental,
  };
}
export type MetadataDraft = ReturnType<typeof createMetadataDraft>;

export function changedMetadata(draft: MetadataDraft, initial: MetadataFields): MetadataEdits {
  const artists = draft.artists
    .filter(({ name }) => name.trim())
    .map(({ name, aliases, role }) => ({ name: name.trim(), aliases: lines(aliases), role }));
  const next: MetadataFields = {
    title: textOrNull(draft.title),
    titles: draft.titles
      .filter(({ name }) => name.trim())
      .map(({ name, textLanguage }) => ({
        textLanguage: textLanguage.trim() || 'unknown',
        name: name.trim(),
      })),
    contextDescription: textOrNull(draft.contextDescription),
    alternativeTitles: lines(draft.alternativeTitles),
    versionLabel: textOrNull(draft.versionLabel),
    artists: artists.length ? artists : null,
    artistGroups: lines(draft.artistGroups),
    album: textOrNull(draft.album),
    releaseType: draft.releaseType,
    alternativeAlbumTitles: lines(draft.alternativeAlbumTitles),
    releaseYear: draft.releaseYear ?? null,
    isCover: draft.isCover,
    isInstrumental: draft.isInstrumental,
  };
  function changed(key: keyof MetadataFields) {
    const before = initial[key];
    const after = next[key];
    const empty = (value: unknown) => value == null || (Array.isArray(value) && !value.length);
    if (key === 'titles') {
      const titles = next.titles ?? [];
      return (
        titles.length !== (initial.titles?.length ?? 0) ||
        titles.some(
          ({ name, textLanguage }, index) =>
            name !== initial.titles?.[index]?.name ||
            textLanguage !== initial.titles?.[index]?.textLanguage,
        )
      );
    }
    return !(empty(before) && empty(after)) && JSON.stringify(before) !== JSON.stringify(after);
  }
  return Object.fromEntries(
    (Object.keys(next) as (keyof MetadataFields)[]).filter(changed).map((key) => [key, next[key]]),
  );
}

export function metadataFieldStatus(proposal: MetadataProposal, key: keyof MetadataFields) {
  const status = proposal.provenance?.[key]?.status;
  if (status) return metadataClaimLabels[status];
  const value = proposal.fields[key];
  if (proposal.uncertainFields?.includes(key)) return 'Uncertain';
  if (value == null || (Array.isArray(value) && !value.length)) return 'No evidence';
  if (!proposal.evidence[key]?.length || (proposal.uncertain && !proposal.uncertainFields?.length))
    return 'Uncertain';
  return 'Matched';
}

export const metadataClaimLabels = {
  verified: 'Verified',
  tentative: 'Tentative',
  conflicting: 'Conflicting',
  missing: 'No evidence',
} as const;

export const metadataReleaseLabels = {
  album: 'Album',
  single: 'Single',
  ep: 'EP',
  compilation: 'Compilation',
} as const;
