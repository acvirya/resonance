import { expect, it } from 'vitest';
import { clientNetworkFailure, sourceFailure } from './source-failure';

it.each([
  ['PaidContentException', 'restricted', false],
  ['PrivateContentException', 'private', false],
  ['ERROR: Private video. Sign in', 'private', false],
  ['Video has been removed by the uploader', 'deleted', false],
  ['This video is not available in your country', 'restricted', false],
  ['Sign in to confirm your age', 'restricted', false],
  ['Connection timed out', 'network', true],
  ['The download connection is not responding', 'network', true],
  ['The audio stream did not respond within 30 seconds', 'network', true],
  ['HTTP Error 503: unavailable', 'network', true],
  ['HTTP Error 403: Forbidden', 'unknown', false],
  ['ClassNotFoundException: ResonanceBridge', 'tools', false],
  ['Could not start the bundled tool yt-dlp', 'tools', false],
  ['NewPipe is not bundled with this adapter', 'tools', false],
])('classifies %s conservatively', (message, code, retryable) => {
  expect(sourceFailure(new Error(message))).toMatchObject({ code, retryable });
});

it('redacts a source URL before truncating long messages', () => {
  const message = `Unable to play ${'x'.repeat(370)} https://user:password@example.test/audio`;
  for (const error of [new Error(message), { code: 'unknown', message, retryable: false }]) {
    const failure = sourceFailure(error);
    expect(failure.message.length).toBeLessThanOrEqual(400);
    expect(failure.message).not.toContain('user');
  }
});

it('keeps HTTP failures on the provider retry policy', () => {
  expect(clientNetworkFailure('Connection reset by peer')).toBe(true);
  expect(clientNetworkFailure('HTTP Error 503: unavailable')).toBe(false);
  expect(clientNetworkFailure('HTTP Error 429: Too Many Requests')).toBe(false);
});
