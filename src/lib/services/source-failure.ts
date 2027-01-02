import { redactErrorText } from './error-text';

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
    typeof error.message === 'string' &&
    'retryable' in error
  )
    return { ...(error as SourceFailure), message: displayMessage(error.message) };
  const message = error instanceof Error ? error.message : String(error ?? '');
  const value = message.toLowerCase();
  if (/private video|video is private|privatecontent/.test(value))
    return { code: 'private', message: 'This video is private.', retryable: false };
  if (
    /video has been removed|video (?:is )?deleted|removed by|no longer available|contentnotavailable/.test(
      value,
    )
  )
    return {
      code: 'deleted',
      message: 'This video was removed or is no longer available.',
      retryable: false,
    };
  if (
    /not available in your country|geo.?restrict|age.?restrict|sign in to confirm your age|members.only|copyright|premium.only|paidcontent|paid content|geographic restriction/.test(
      value,
    )
  )
    return {
      code: 'restricted',
      message: 'This video has region, age, or account restrictions.',
      retryable: false,
    };
  if (
    /unknownhost|unreachable|broken pipe|socket|offline|failed to connect|name resolution|no route to host|unexpected eof|error decoding response body|timed? ?out|timeout|batas waktu|connection|network|koneksi|did not respond|not responding|tidak merespons|dns|resolve host|error sending request|http[^\n]*\b(?:429|50[234])\b/.test(
      value,
    )
  )
    return { code: 'network', message: 'Could not connect to the audio source.', retryable: true };
  if (
    /classnotfound|could not find or load|could not start the bundled tool|not bundled|not found.*yt-dlp|no such file/.test(
      value,
    )
  )
    return {
      code: 'tools',
      message: 'The audio extraction tools are unavailable.',
      retryable: false,
    };
  return {
    code: 'unknown',
    message: displayMessage(message),
    retryable: false,
  };
}
export function clientNetworkFailure(error: unknown): boolean {
  const message = error instanceof Error ? error.message :
    typeof error === 'object' && error && 'message' in error ? String(error.message) : String(error);
  return sourceFailure(error).code === 'network' &&
    !/http (?:error|status)|too many requests|\b(?:403|408|429|5\d\d)\b|sign in to confirm/i.test(message);
}

function displayMessage(message: string): string {
  return redactErrorText(message).slice(0, 400) || 'Could not play the audio source.';
}
