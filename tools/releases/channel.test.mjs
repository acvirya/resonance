import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import {
  androidReleaseConfig,
  checksums,
  releaseConfig,
  manifest,
  taggedVersion,
} from './channel.mjs';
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
  assert.equal(config.bundle.windows, undefined);
});
test('Windows signing uses the selected certificate and timestamps issued signatures', () => {
  const thumbprint = '0123456789abcdef'.repeat(2) + '01234567';
  const config = (signing) => releaseConfig(key, '1.2.3', undefined, signing).bundle.windows;
  for (const invalid of [undefined, '', `${thumbprint} `, 'G'.repeat(40)])
    assert.throws(() => config({ thumbprint: invalid, selfSigned: true }), /thumbprint/);
  const expected = { certificateThumbprint: thumbprint, digestAlgorithm: 'sha256' };
  assert.deepEqual(config({ thumbprint, selfSigned: true }), expected);
  assert.deepEqual(config({ thumbprint }), {
    ...expected,
    timestampUrl: 'http://timestamp.digicert.com',
    tsp: true,
  });
});
test('release tags use matching versions across the build inputs', () => {
  assert.equal(taggedVersion('v1.2.3-rc.1', { app: '1.2.3-rc.1' }), '1.2.3-rc.1');
  assert.throws(() => taggedVersion('v1.2.3', { app: '1.2.4' }), /app version/);
  for (const tag of ['1.2.3', 'v01.2.3', 'v1.2.3-rc.01', 'v1.2.3-', 'v1.2.3+other'])
    assert.throws(() => taggedVersion(tag, {}));
  assert.deepEqual(androidReleaseConfig('1.2.3', '30').bundle.android, { versionCode: 30 });
  for (const code of [undefined, '01', '0', '-1', '1.5', '2100000001'])
    assert.throws(() => androidReleaseConfig('1.2.3', code));
});
test('a candidate can use a separate HTTPS feed baked into the build', () => {
  const endpoint = 'https://downloads.example/rc/latest.json';
  assert.deepEqual(releaseConfig(key, '1.2.3-rc.1', endpoint).plugins.updater.endpoints, [
    endpoint,
  ]);
  for (const invalid of [
    'http://downloads.example/latest.json',
    `${endpoint}#fragment`,
    `${endpoint}?a=1`,
    'https://downloads.example/other.json',
  ])
    assert.throws(() => releaseConfig(key, '1.2.3', invalid));
});
test('the checksum file is deterministic and rejects collisions or missing artifacts', async (t) => {
  const root = await mkdtemp(join(tmpdir(), 'resonance-release-checksums-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  const apk = join(root, 'Android.apk');
  const installer = join(root, 'Windows x64.exe');
  await Promise.all([writeFile(apk, ''), writeFile(installer, 'abc')]);
  assert.equal(
    await checksums([installer, apk]),
    'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  Android.apk\n' +
      'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  Windows x64.exe\n',
  );
  await assert.rejects(checksums([apk, apk]), /unique/);
  await assert.rejects(checksums([join(root, 'missing.apk')]), /ENOENT/);
  await assert.rejects(checksums([]), /at least one/);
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

test('the config CLI writes the self-signed Windows overlay', async (t) => {
  const root = await mkdtemp(join(tmpdir(), 'resonance-windows-signing-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  const output = join(root, 'config.json');
  const script = fileURLToPath(new URL('./channel.mjs', import.meta.url));
  const run = promisify(execFile);
  const args = [script, 'config', '1.2.3-rc.1', output];
  const env = {
    ...process.env,
    RESONANCE_UPDATE_PUBLIC_KEY: key,
    RESONANCE_UPDATE_ENDPOINT: 'https://downloads.example/staging/latest.json',
    RESONANCE_WINDOWS_SELF_SIGNED: 'true',
    RESONANCE_WINDOWS_CERTIFICATE_THUMBPRINT: '',
  };
  await assert.rejects(run(process.execPath, args, { env }), /thumbprint/);
  const thumbprint = 'A'.repeat(40);
  await run(process.execPath, args, {
    env: { ...env, RESONANCE_WINDOWS_CERTIFICATE_THUMBPRINT: thumbprint },
  });
  const config = JSON.parse(await readFile(output, 'utf8'));
  assert.deepEqual(config.bundle.windows, {
    certificateThumbprint: thumbprint,
    digestAlgorithm: 'sha256',
  });
  assert.equal(config.plugins.updater.requireSignedVersion, true);
});

test('the manifest CLI points staged installers at the configured HTTPS feed directory', async (t) => {
  const root = await mkdtemp(join(tmpdir(), 'resonance-release-manifest-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  const installer = join(root, 'Resonance RC.exe');
  const output = join(root, 'latest.json');
  const endpoint = 'https://downloads.example/staging/latest.json';
  const script = fileURLToPath(new URL('./channel.mjs', import.meta.url));
  const run = promisify(execFile);
  await Promise.all([writeFile(installer, 'binary'), writeFile(`${installer}.sig`, signature)]);
  const args = [script, 'manifest', '1.2.3', installer, '--staging-feed', output];
  await assert.rejects(
    run(process.execPath, args, {
      env: { ...process.env, RESONANCE_UPDATE_ENDPOINT: `${endpoint}?preview=1` },
    }),
    /staging feed/,
  );
  await run(process.execPath, args, {
    env: { ...process.env, RESONANCE_UPDATE_ENDPOINT: endpoint },
  });
  const published = JSON.parse(await readFile(output, 'utf8'));
  assert.equal(
    published.platforms['windows-x86_64'].url,
    'https://downloads.example/staging/Resonance%20RC.exe',
  );
});

test('Android feed only advertises a matching beta APK', async (t) => {
  const root = await mkdtemp(join(tmpdir(), 'resonance-android-feed-'));
  t.after(() => rm(root, { recursive: true, force: true }));
  const apk = join(root, 'Resonance_1.2.3-beta.4_arm64.apk');
  const output = join(root, 'android.json');
  const cli = fileURLToPath(new URL('./channel.mjs', import.meta.url));
  const publish = (version) =>
    promisify(execFile)(process.execPath, [cli, 'android-manifest', version, apk, output]);
  await assert.rejects(publish('1.2.3-beta.4'), /ENOENT/);
  await writeFile(apk, 'test');
  await assert.rejects(publish('1.2.3-beta.5'), /matching ARM64 APK/);
  await assert.rejects(publish('1.2.3-rc.1'), /BETA_VERSION/);
  await publish('1.2.3-beta.4');
  assert.deepEqual(JSON.parse(await readFile(output, 'utf8')), { version: '1.2.3-beta.4' });
});
