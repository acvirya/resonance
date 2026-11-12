import { expect, it } from 'vitest';
import { sourceFailure } from './source-failure';

it.each([
  ['ERROR: Private video. Sign in', 'private', false],
  ['Video has been removed by the uploader', 'deleted', false],
  ['This video is not available in your country', 'restricted', false],
  ['Sign in to confirm your age', 'restricted', false],
  ['Connection timed out', 'network', true],
  ['HTTP Error 503: unavailable', 'network', true],
  ['HTTP Error 403: Forbidden', 'unknown', false],
  ['ClassNotFoundException: ResonanceBridge', 'tools', false],
])('classifies %s conservatively', (message, code, retryable) => {
  expect(sourceFailure(new Error(message))).toMatchObject({ code, retryable });
});
