import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { randomBytes, randomUUID } from 'node:crypto';
import { copyFile, mkdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { releaseConfig } from './channel.mjs';

assert.equal(process.platform, 'win32');
const directory = join(tmpdir(), 'resonance-update-' + randomUUID().replaceAll('-', ''));
const caKey = join(directory, 'ca.key');
const signingKey = join(directory, 'updater.key');
const password = randomBytes(24).toString('hex');
const cli = resolve('node_modules/@tauri-apps/cli/tauri.js');
const target = 'x86_64-pc-windows-msvc';
const cargoTarget = resolve(process.env.CARGO_TARGET_DIR ?? 'src-tauri/target');
const channel = 'https://127.0.0.1:9412/staging';
const productName = 'Resonance Updater Test';
const thumbprint = process.env.RESONANCE_WINDOWS_CERTIFICATE_THUMBPRINT;
const signing = thumbprint ? { thumbprint, selfSigned: true } : undefined;
const channelCli = resolve('tools/releases/channel.mjs');
let signedBuildStarted = false;

function run(executable, args, options) {
  const result = spawnSync(executable, args, { stdio: 'inherit', ...options });
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`${executable} exited with status ${result.status}`);
}

await mkdir(directory);
try {
  const openssl = (args) => run('openssl', args, { cwd: directory, stdio: 'ignore' });
  openssl([
    'req',
    '-new',
    '-x509',
    '-newkey',
    'rsa:2048',
    '-noenc',
    '-days',
    '2',
    '-subj',
    '/CN=Resonance loopback test CA',
    '-addext',
    'basicConstraints=critical,CA:TRUE',
    '-addext',
    'keyUsage=critical,keyCertSign,cRLSign',
    '-keyout',
    'ca.key',
    '-out',
    'ca.pem',
  ]);
  openssl([
    'req',
    '-new',
    '-newkey',
    'rsa:2048',
    '-noenc',
    '-subj',
    '/CN=127.0.0.1',
    '-keyout',
    'https.key',
    '-out',
    'https.csr',
  ]);
  await writeFile(
    join(directory, 'https.ext'),
    [
      'basicConstraints=critical,CA:FALSE',
      'keyUsage=critical,digitalSignature,keyEncipherment',
      'extendedKeyUsage=serverAuth',
      'subjectAltName=IP:127.0.0.1',
      '',
    ].join('\n'),
  );
  openssl([
    'x509',
    '-req',
    '-in',
    'https.csr',
    '-CA',
    'ca.pem',
    '-CAkey',
    'ca.key',
    '-CAcreateserial',
    '-days',
    '2',
    '-out',
    'https.pem',
    '-extfile',
    'https.ext',
  ]);
  run(process.execPath, [cli, 'signer', 'generate', '--ci', '-w', signingKey, '-p', password], {
    stdio: 'ignore',
  });
  const publicKey = await readFile(signingKey + '.pub', 'utf8');
  const env = {
    ...process.env,
    CARGO_TARGET_DIR: cargoTarget,
    RESONANCE_TEST_UPDATE_CA_PEM: await readFile(join(directory, 'ca.pem'), 'utf8'),
    TAURI_SIGNING_PRIVATE_KEY: await readFile(signingKey, 'utf8'),
    TAURI_SIGNING_PRIVATE_KEY_PASSWORD: password,
  };
  delete env.RESONANCE_GOOGLE_OAUTH_CLIENT_ID;
  delete env.RESONANCE_GOOGLE_OAUTH_CLIENT_SECRET;
  for (const [releaseVersion, file] of [
    ['0.1.2-rc.1', 'previous.json'],
    ['0.1.2-rc.2', 'latest.json'],
  ]) {
    const config = join(directory, releaseVersion + '.json');
    await writeFile(
      config,
      JSON.stringify({
        ...releaseConfig(publicKey, releaseVersion, channel + '/latest.json', signing),
        identifier: 'com.virya.resonance-test-update',
        productName,
      }),
    );
    signedBuildStarted = Boolean(signing);
    run(
      process.execPath,
      [
        cli,
        'build',
        '--ci',
        '--target',
        target,
        '--features',
        'test-tools',
        '--bundles',
        'nsis',
        '--config',
        config,
      ],
      { env },
    );
    const name = `${productName}_${releaseVersion}_x64-setup.exe`;
    const installer = join(cargoTarget, target, 'release/bundle/nsis', name);
    await copyFile(installer, join(directory, name));
    await copyFile(installer + '.sig', join(directory, name + '.sig'));
    run(
      process.execPath,
      [
        channelCli,
        'manifest',
        releaseVersion,
        join(directory, name),
        '--staging-feed',
        join(directory, file),
      ],
      { env: { ...env, RESONANCE_UPDATE_ENDPOINT: channel + '/latest.json' } },
    );
  }
} finally {
  await rm(caKey, { force: true });
  await rm(signingKey, { force: true });
  if (signedBuildStarted) {
    // Tauri signs bundled executables in place. Restore the pinned tools for local development.
    await rm(resolve('src-tauri/resources/online/ready'), { force: true });
    run(process.execPath, [resolve('tools/online/prepare.mjs')]);
  }
}
console.log(`node tools/releases/windows-updater-smoke.mjs "${directory}"`);
