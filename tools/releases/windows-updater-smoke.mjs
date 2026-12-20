import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomBytes, randomUUID } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { readFile, stat } from 'node:fs/promises';
import { createServer } from 'node:https';
import { createServer as createListener } from 'node:net';
import { tmpdir } from 'node:os';
import { join, resolve, dirname, basename } from 'node:path';
import { Transform } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import { setTimeout as wait } from 'node:timers/promises';
import { chromium, expect } from '@playwright/test';
import { assertIsolatedTestExecutable } from '../windows/native-profile.mjs';
import { version } from './channel.mjs';

const channel = 'https://127.0.0.1:9412';
const stagingPath = '/staging';
const latestPath = `${stagingPath}/latest.json`;
const previousPath = `${stagingPath}/previous.json`;
const product = 'Resonance Updater Test';
const target = 'windows-x86_64';
const youtubeId = randomBytes(8).toString('base64url');
const track = {
  id: `youtube:${youtubeId}`,
  youtubeId,
  title: `Updater test track ${youtubeId}`,
  rawTitle: `Updater test track ${youtubeId}`,
  duration: 53,
  source: 'youtube',
};
const playlistId = randomUUID();
const playlistName = 'Updater test playlist';

assert.equal(process.platform, 'win32');
assert.ok(process.argv[2], 'Pass the temporary staging directory');
const directory = resolve(process.argv[2]);
assert.equal(dirname(directory).toLowerCase(), resolve(tmpdir()).toLowerCase());
assert.match(basename(directory), /^resonance-update-[a-f\d]{32}$/);
const installed = join(directory, 'installed');
const executable = join(installed, 'tauri-app.exe');

async function release(manifestName) {
  const manifest = JSON.parse(await readFile(join(directory, manifestName), 'utf8'));
  const name = `${product}_${version(manifest.version)}_x64-setup.exe`;
  const artifact = manifest.platforms[target];
  const path = `${stagingPath}/${encodeURIComponent(name)}`;
  assert.equal(artifact.url, `${channel}${path}`);
  const file = join(directory, name);
  assert.equal(artifact.signature, (await readFile(`${file}.sig`, 'utf8')).trim());
  return { manifest, path, file, size: (await stat(file)).size };
}

const [old, current] = await Promise.all([release('previous.json'), release('latest.json')]);
let mode = 'normal';
const server = createServer(
  {
    key: await readFile(join(directory, 'https.key')),
    cert: await readFile(join(directory, 'https.pem')),
  },
  async (request, response) => {
    const path = request.url;
    if (path === latestPath || path === previousPath) {
      const manifest = path === latestPath ? current.manifest : old.manifest;
      const body =
        mode === 'wrong-version' && path === latestPath
          ? { ...manifest, version: '9999.0.0' }
          : manifest;
      response.writeHead(200, { 'Content-Type': 'application/json' }).end(JSON.stringify(body));
      return;
    }
    const asset = [old, current].find((release) => release.path === path);
    if (!asset) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, {
      'Content-Length': asset.size,
      'Content-Type': 'application/octet-stream',
    });
    const stream = createReadStream(asset.file);
    try {
      if (mode === 'corrupt' && asset === current) {
        let first = true;
        const changeOneByte = new Transform({
          transform(chunk, _encoding, push) {
            if (first) {
              chunk[0] ^= 1;
              first = false;
            }
            push(null, chunk);
          },
        });
        await pipeline(stream, changeOneByte, response);
      } else {
        await pipeline(stream, response);
      }
    } catch (error) {
      if (error.code !== 'ERR_STREAM_PREMATURE_CLOSE') console.error(error.message);
    }
  },
);

const listener = createListener();
await new Promise((ok, fail) => listener.listen(0, '127.0.0.1', ok).once('error', fail));
const debugUrl = `http://127.0.0.1:${listener.address().port}`;
await new Promise((ok, fail) => listener.close((error) => (error ? fail(error) : ok())));

let app, browser, page;
function exited(child) {
  if (child.exitCode !== null || child.signalCode !== null) return Promise.resolve(child.exitCode);
  return new Promise((ok, fail) => child.once('exit', ok).once('error', fail));
}

async function attach(timeout) {
  const deadline = Date.now() + timeout;
  let lastError;
  do {
    try {
      browser = await chromium.connectOverCDP(debugUrl, { timeout: 1500 });
      const context = browser.contexts()[0];
      page =
        context.pages().find((page) => page.url().startsWith('http://tauri.localhost')) ??
        context.pages()[0] ??
        (await context.waitForEvent('page', { timeout: 1500 }));
      await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible({
        timeout: 5000,
      });
      return;
    } catch (error) {
      lastError = error;
      await browser?.close().catch(() => {});
      browser = page = undefined;
      await wait(500);
    }
  } while (Date.now() < deadline);
  throw lastError;
}

async function launch() {
  await assertIsolatedTestExecutable(executable);
  const { port } = new URL(debugUrl);
  const env = {
    ...process.env,
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`,
  };
  // The staging package identity provides a persistent, separate profile across installer restarts.
  delete env.RESONANCE_TEST_PROFILE;
  app = spawn(executable, [], { env, stdio: 'ignore', windowsHide: true });
  await attach(30_000);
}

function invoke(name, args) {
  return page.evaluate(({ name, args }) => window.__TAURI_INTERNALS__.invoke(name, args), {
    name,
    args,
  });
}

async function assertCatalogue(expectedVersion) {
  assert.equal((await invoke('update_status')).currentVersion, expectedVersion);
  const page = await invoke('library_query', {
    query: { scope: 'favorites', search: track.title, limit: 1 },
  });
  assert.equal(page.tracks[0]?.youtubeId, track.youtubeId);
  assert.equal(
    (await invoke('playlist_catalogue')).find(({ id }) => id === playlistId)?.name,
    playlistName,
  );
}

async function backupNames() {
  const backups = await invoke('catalogue_backups');
  return new Set(backups.filter(({ kind }) => kind === 'before-update').map(({ name }) => name));
}

async function installAndReconnect(offer) {
  const disconnect = page.waitForEvent('close', { timeout: 120_000 });
  await Promise.all([
    invoke('update_install', { offerId: offer.id }).catch((error) => {
      if (!/Target.*closed|Execution context|detached/.test(String(error))) throw error;
    }),
    disconnect,
  ]);
  await browser.close().catch(() => {});
  browser = page = undefined;
  await attach(120_000);
}

try {
  await new Promise((ok, fail) => server.listen(9412, '127.0.0.1', ok).once('error', fail));
  assert.equal(
    await exited(
      spawn(old.file, ['/S', `/D=${installed}`], { stdio: 'ignore', windowsHide: true }),
    ),
    0,
  );
  await launch();
  await invoke('library_action', { track, action: 'favorite' });
  await invoke('playlist_mutate', { id: playlistId, action: 'create', name: playlistName });
  await assertCatalogue(old.manifest.version);
  console.log(`Installed ${old.manifest.version} and seeded a favourite and playlist`);

  for (const scenario of ['corrupt', 'wrong-version']) {
    mode = scenario;
    const offer = await invoke('update_check', { rollback: false });
    const expectedVersion = scenario === 'corrupt' ? current.manifest.version : '9999.0.0';
    assert.equal(offer.version, expectedVersion);
    const expectedError = scenario === 'corrupt' ? /signature/i : /signed for version/i;
    await assert.rejects(invoke('update_install', { offerId: offer.id }), expectedError);
    await assertCatalogue(old.manifest.version);
    console.log(`Rejected ${scenario} package and kept the current installation`);
  }

  mode = 'normal';
  const upgrade = await invoke('update_check', { rollback: false });
  assert.equal(upgrade.version, current.manifest.version);
  const backups = await backupNames();
  await installAndReconnect(upgrade);
  await assertCatalogue(current.manifest.version);
  assert.ok([...(await backupNames())].some((name) => !backups.has(name)));
  console.log(`Upgraded to ${current.manifest.version} with a backup and catalogue intact`);

  const rollback = await invoke('update_check', { rollback: true });
  assert.equal(rollback.version, old.manifest.version);
  assert.equal(rollback.rollback, true);
  await installAndReconnect(rollback);
  await assertCatalogue(old.manifest.version);
  console.log(`Rolled back to ${old.manifest.version} with catalogue intact`);
} finally {
  await page
    ?.evaluate(async () => {
      const tauri = window.__TAURI_INTERNALS__;
      await tauri.invoke('set_close_behavior', { behavior: 'quit' });
      await tauri.invoke('plugin:window|close', { label: 'main' });
    })
    .catch(() => {});
  await browser?.close().catch(() => {});
  if (app?.exitCode === null) app.kill();
  server.closeAllConnections();
  await new Promise((ok) => server.close(ok));
}
