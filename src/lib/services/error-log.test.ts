import { expect, test } from 'vitest';
import { redactErrorText } from './error-text';

test('redacts stream tokens, remote credentials, and authorization headers', () => {
  expect(
    redactErrorText(
      'Cannot load https://user:password@example.test/audio?signature=secret#private\n' +
        'http://127.0.0.1:2500/stream/private-token?secret=value\n' +
        'Authorization: Bearer secret-value\nCookie: private=1',
    ),
  ).toBe(
    'Cannot load https://example.test/audio\n' +
      'http://127.0.0.1:2500/stream/[redacted]\n' +
      '[redacted header]\n[redacted header]',
  );
});

test('redacts API keys and bounds stored error details', () => {
  expect(redactErrorText('Unknown API key="private" and sk-or-v1-private')).toBe(
    'Unknown API key="[redacted]" and [redacted key]',
  );
  expect(redactErrorText('a'.repeat(4000))).toHaveLength(3000);
});
