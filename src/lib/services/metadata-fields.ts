import type { MetadataEdits } from '$lib/types/metadata-ai';
import type { Track } from '$lib/types/music';

export function catalogueFields(track: Track): MetadataEdits {
  const metadata = track.metadata;
  return {
    titles: metadata?.titles?.length
      ? metadata.titles
      : [{ name: track.title, textLanguage: 'unknown' }],
    artists: metadata?.artists ?? (track.artist ? [track.artist] : []),
    album: track.album ?? null,
    contextDescription: metadata?.contextDescription ?? null,
  };
}

export function createMetadataDraft(fields: MetadataEdits) {
  return {
    titles: fields.titles?.map((title) => ({ ...title })) ?? [],
    artists: (fields.artists ?? []).map((name) => ({ name })),
    album: fields.album ?? '',
    contextDescription: fields.contextDescription ?? '',
  };
}
export type MetadataDraft = ReturnType<typeof createMetadataDraft>;

export function changedMetadata(draft: MetadataDraft, initial: MetadataEdits): MetadataEdits {
  const titles = draft.titles
    .filter(({ name }) => name.trim())
    .map(({ name, textLanguage }) => ({
      name: name.trim(),
      textLanguage: textLanguage.trim() || 'unknown',
    }));
  const artists = [...new Set(draft.artists.map(({ name }) => name.trim()).filter(Boolean))];
  const contextDescription = draft.contextDescription.trim() || null;
  const album = draft.album.trim() || null;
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
    ...(album !== (initial.album ?? null) && { album }),
    ...(contextDescription !== (initial.contextDescription ?? null) && { contextDescription }),
  };
}
