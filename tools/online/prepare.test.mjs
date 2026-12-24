import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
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
