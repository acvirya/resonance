export type SourceFailureCode =
  'deleted' | 'private' | 'restricted' | 'network' | 'tools' | 'unknown';
export interface SourceFailure {
  code: SourceFailureCode;
  message: string;
  retryable: boolean;
}

/** Unknown failures remain manual retries: a generic HTTP 403 is not proof of a private video. */
export function sourceFailure(error: unknown): SourceFailure {
  if (
    error &&
    typeof error === 'object' &&
    'code' in error &&
    'message' in error &&
    'retryable' in error
  )
    return error as SourceFailure;
  const message = error instanceof Error ? error.message : String(error ?? '');
  const value = message.toLowerCase();
  if (/private video|video is private|privatecontent/.test(value))
    return { code: 'private', message: 'Video ini bersifat private.', retryable: false };
  if (
    /video has been removed|video (?:is )?deleted|removed by|no longer available|contentnotavailable/.test(
      value,
    )
  )
    return {
      code: 'deleted',
      message: 'Video ini telah dihapus atau tidak lagi tersedia.',
      retryable: false,
    };
  if (
    /not available in your country|geo.?restrict|age.?restrict|sign in to confirm your age|members.only|copyright|premium.only/.test(
      value,
    )
  )
    return {
      code: 'restricted',
      message: 'Video ini dibatasi wilayah, usia, atau akses akun.',
      retryable: false,
    };
  if (
    /timed? ?out|timeout|batas waktu|connection|network|koneksi|tidak merespons|dns|resolve host|error sending request|http[^\n]*\b(?:429|50[234])\b/.test(
      value,
    )
  )
    return { code: 'network', message: 'Koneksi ke sumber audio bermasalah.', retryable: true };
  if (
    /classnotfound|could not find or load|not found.*yt-dlp|no such file|tools.*belum/.test(value)
  )
    return {
      code: 'tools',
      message: 'Perangkat ekstraksi audio belum tersedia.',
      retryable: false,
    };
  return {
    code: 'unknown',
    message: message.slice(0, 400) || 'Sumber audio gagal diputar.',
    retryable: false,
  };
}
