import type { Track } from '$lib/types/music';

export function normalizeTitleLanguage(language: string): string {
  return language.trim().toLowerCase();
}

export function localizedTrackTitles(track: Track) {
  return track.metadata?.titles ?? track.sessionTitles ?? [];
}

export function displayTitleVariants(track: Track) {
  return localizedTrackTitles(track);
}

export function trackTitle(track: Track, language: string, fallback: string): string {
  const preferred = normalizeTitleLanguage(language);
  if (preferred === 'original') return track.title;
  const titles = displayTitleVariants(track);
  const find = (language: string) =>
    titles.find((title) => title.name && normalizeTitleLanguage(title.textLanguage) === language)
      ?.name;
  const fallbackLanguage = normalizeTitleLanguage(fallback);
  return (
    find(preferred) ??
    (preferred === 'unknown' ? track.title : find(fallbackLanguage)) ??
    track.title
  );
}
