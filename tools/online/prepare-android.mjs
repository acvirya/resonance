import { mkdir, readFile, writeFile, copyFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { fetchVerifiedAsset } from './prepare.mjs';
import { preparePot } from './pot.mjs';

const output = process.argv[2];
if (!output) throw new Error('Pass the Android build output directory');
const cache = fileURLToPath(new URL('../../.online-tools-cache/downloads/', import.meta.url));
const lock = JSON.parse(await readFile(new URL('./artifacts.lock.json', import.meta.url), 'utf8'));
const libs = join(output, 'libs');
const raw = join(output, 'res', 'raw');
const notices = join(output, 'assets', 'newpipe');
await Promise.all([cache, libs, notices, raw].map((path) => mkdir(path, { recursive: true })));

for (const asset of lock.assets) {
  const jar = asset.name.endsWith('.jar') && !['rhino-engine.jar', 'kotlin-stdlib.jar'].includes(asset.name);
  // The app resource overrides the older script inside youtubedl-android's AAR.
  if (asset.name === 'yt-dlp') {
    await writeFile(join(raw, 'ytdlp'), await fetchVerifiedAsset(cache, asset));
    continue;
  }
  if (!jar && asset.name !== 'NEWPIPE-LICENSE.txt') continue;
  const bytes = await fetchVerifiedAsset(cache, asset);
  await writeFile(join(jar ? libs : notices, asset.name), bytes);
}
await copyFile(new URL('./THIRD_PARTY.md', import.meta.url), join(notices, 'THIRD_PARTY.md'));
await copyFile(new URL('../../LICENSE', import.meta.url), join(notices, 'RESONANCE-GPL-3.0.txt'));
await preparePot(join(cache, '..', 'pot'), join(output, 'assets'), 'android');
