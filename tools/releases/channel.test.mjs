import { test } from 'node:test';
import assert from 'node:assert/strict';
import { releaseConfig, manifest } from './channel.mjs';
const key = Buffer.from(
  'untrusted comment: test public key\n' + Buffer.alloc(42).toString('base64'),
).toString('base64');
const signature = Buffer.from(
  'untrusted comment: test\nsignature\ntrusted comment: timestamp:1\tfile:app.exe\tversion:1.2.3\nsignature',
).toString('base64');
test('release configuration requires a public key and enables version-bound signed artifacts', () => {
  assert.throws(() => releaseConfig('', '1.2.3'));
  assert.throws(() => releaseConfig('private key', '1.2.3'));
  assert.throws(() => releaseConfig(key, 'latest'));
  const config = releaseConfig(key, '1.2.3');
  assert.equal(config.bundle.createUpdaterArtifacts, true);
  assert.equal(config.plugins.updater.requireSignedVersion, true);
  assert.equal(config.plugins.updater.pubkey, key);
});
test('release manifest rejects unsigned, relabelled and insecure artifacts', () => {
  for (const invalid of ['', 'corrupt'])
    assert.throws(() => manifest('1.2.3', 'https://example.com/app.exe', invalid));
  assert.throws(() => manifest('1.2.4', 'https://example.com/app.exe', signature));
  for (const url of ['http://example.com/app.exe', 'https://user:secret@example.com/app.exe'])
    assert.throws(() => manifest('1.2.3', url, signature));
  assert.equal(
    manifest('1.2.3', 'https://example.com/app.exe', signature).platforms['windows-x86_64']
      .signature,
    signature,
  );
});
