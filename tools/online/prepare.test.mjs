import { test } from 'node:test';
import assert from 'node:assert/strict';
import { digest, verify, validateEntries } from './prepare.mjs';
test('pinned binary checks reject corruption and malformed checksums', () => {
  const bytes = Buffer.from('verified dependency');
  verify(bytes, digest(bytes));
  assert.throws(() => verify(Buffer.from('modified'), digest(bytes)));
  assert.throws(() => verify(bytes, ''));
});
test('archives cannot escape the generated resource directory', () => {
  validateEntries('jdk-17/bin/java.exe\nlib/example.jar\n');
  for (const path of [
    '../file',
    'folder/../../file',
    '/absolute',
    'D:\\escape',
    '\\server\\file',
    'folder\\..\\file',
  ])
    assert.throws(() => validateEntries(path));
});
