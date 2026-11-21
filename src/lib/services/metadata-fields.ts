import type { MetadataEdits, MetadataFields } from '$lib/types/metadata-ai';
import type { Track } from '$lib/types/music';

export function catalogueFields(track: Track): MetadataFields {
  const metadata = track.metadata;
  return {
    titles: metadata?.titles?.length
      ? metadata.titles
      : [{ name: track.title, textLanguage: 'unknown' }],
    artists: metadata?.artists ?? (track.artist ? [track.artist] : []),
    contextDescription: metadata?.contextDescription ?? null,
  };
}

export function createMetadataDraft(fields: MetadataFields) {
  return {
    titles: fields.titles?.map((title) => ({ ...title })) ?? [],
    artists: (fields.artists ?? []).map((name) => ({ name })),
    contextDescription: fields.contextDescription ?? '',
  };
}
export type MetadataDraft = ReturnType<typeof createMetadataDraft>;

export function changedMetadata(draft: MetadataDraft, initial: MetadataFields): MetadataEdits {
  const titles = draft.titles
    .filter(({ name }) => name.trim())
    .map(({ name, textLanguage }) => ({
      name: name.trim(),
      textLanguage: textLanguage.trim() || 'unknown',
    }));
  const artists = [...new Set(draft.artists.map(({ name }) => name.trim()).filter(Boolean))];
  const contextDescription = draft.contextDescription.trim() || null;
  const sameTitles =
    titles.length === (initial.titles?.length ?? 0) &&
    titles.every(
      (title, index) =>
        title.name === initial.titles?.[index].name &&
        title.textLanguage === initial.titles[index].textLanguage,
    );
  return {
    ...(!sameTitles && { titles }),
    ...(JSON.stringify(artists) !== JSON.stringify(initial.artists ?? []) && { artists }),
    ...(contextDescription !== (initial.contextDescription ?? null) && { contextDescription }),
  };
}
