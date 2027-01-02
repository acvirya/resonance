import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { checkReleases } from './check-releases.mjs';
import { digest, readReleaseFfmpeg, verify, validateEntries } from './prepare.mjs';
test('pinned binary checks reject corruption and malformed checksums', () => {
  const bytes = Buffer.from('verified dependency');
  verify(bytes, digest(bytes));
  assert.throws(() => verify(Buffer.from('modified'), digest(bytes)));
  assert.throws(() => verify(bytes, ''));
});

test('release audio tools require the executables and corresponding build notices', async () => {
  const directory = await mkdtemp(join(tmpdir(), 'resonance-release-ffmpeg-'));
  try {
    await mkdir(join(directory, 'bin'));
    for (const file of ['bin/ffmpeg.exe', 'bin/ffprobe.exe', 'BUILD.txt', 'COPYING.LGPLv2.1']) {
      await writeFile(join(directory, file), file);
    }
    await assert.rejects(readReleaseFfmpeg(directory), { code: 'ENOENT' });
    await writeFile(join(directory, 'COPYING.GPLv2'), 'GPL');
    assert.deepEqual(
      (await readReleaseFfmpeg(directory)).map(({ path }) => path),
      [
        'ffmpeg.exe',
        'ffprobe.exe',
        'ffmpeg-distribution/BUILD.txt',
        'ffmpeg-distribution/COPYING.GPLv2',
        'ffmpeg-distribution/COPYING.LGPLv2.1',
      ],
    );
  } finally {
    await rm(directory, { recursive: true, force: true });
  }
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

test('release checks detect stale resolver versions and unavailable registries together', async () => {
  const outdated = async (url) => {
    if (url.includes('maven')) throw new Error('Registry unavailable');
    return '0.0.0';
  };
  await assert.rejects(checkReleases(outdated), (error) => {
    assert.match(error.message, /yt-dlp pinned at .*latest stable is 0.0.0/);
    assert.match(error.message, /NewPipeExtractor pinned at/);
    assert.match(error.message, /Registry unavailable/);
    return true;
  });
});

test('release checks accept matching stable versions and reject missing metadata', async () => {
  const read = (path) => readFile(new URL(path, import.meta.url), 'utf8');
  const { versions } = JSON.parse(await read('./artifacts.lock.json'));
  const plugins = JSON.parse(await read('./pot.lock.json'));
  const gradle = await read('../../src-tauri/gen/android/app/build.gradle.kts');
  const registry = {
    'yt-dlp/yt-dlp': versions.ytDlp,
    'TeamNewPipe/NewPipeExtractor': versions.newpipe,
    'denoland/deno': versions.deno,
    'maven-metadata.xml': gradle.match(/youtubedl-android:library:([^"]+)"/)[1],
    'bgutil-ytdlp-pot-provider': plugins.find((p) => p.name.startsWith('bgutil_ytdlp')).name.split('-')[1],
    'yt-dlp-getpot-wpc': plugins.find((p) => p.name.startsWith('yt_dlp_getpot')).name.split('-')[1],
  };
  const latest = (url) => registry[Object.keys(registry).find((key) => url.includes(key))];
  assert.equal((await checkReleases(latest)).length, 6);
  delete registry['denoland/deno'];
  await assert.rejects(checkReleases(latest), /Missing version for Deno/);
});
