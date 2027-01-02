import { createHash } from 'node:crypto';
import { cp, mkdir, readFile, readdir, rm, writeFile, access } from 'node:fs/promises';
import { spawn } from 'node:child_process';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { preparePot, potInputs } from './pot.mjs';

const releaseFfmpegFiles = [
  'bin/ffmpeg.exe',
  'bin/ffprobe.exe',
  'BUILD.txt',
  'COPYING.GPLv2',
  'COPYING.LGPLv2.1',
];

export const digest = (bytes) => createHash('sha256').update(bytes).digest('hex');
export function verify(bytes, expected) {
  if (!/^[a-f0-9]{64}$/.test(expected) || digest(bytes) !== expected)
    throw new Error('Online dependency checksum mismatch');
}
export function validateEntries(list) {
  for (const entry of list.split(/\r?\n/).filter(Boolean)) {
    if (/^[\\/]|^[a-z]:/i.test(entry) || entry.replaceAll('\\', '/').split('/').includes('..'))
      throw new Error('Unsafe archive path');
  }
}
export async function run(program, args) {
  return new Promise((done, fail) => {
    const child = spawn(program, args, { windowsHide: true, shell: false });
    let out = '',
      err = '';
    child.stdout.on('data', (b) => {
      out += b;
    });
    child.stderr.on('data', (b) => {
      err += b;
    });
    child.on('error', fail);
    child.on('close', (code) => (code === 0 ? done(out) : fail(new Error(`${program}: ${err}`))));
  });
}

export async function fetchVerifiedAsset(cache, asset) {
  if (!/^[\w.-]+$/.test(asset.name)) throw new Error('Invalid artifact name');
  const archive = join(cache, asset.name);
  try {
    const bytes = await readFile(archive);
    verify(bytes, asset.sha256);
    return bytes;
  } catch {
    console.log(`Fetching ${asset.name}...`);
    const response = await fetch(asset.url, { signal: AbortSignal.timeout(180_000) });
    if (!response.ok) throw new Error(`${asset.url}: HTTP ${response.status}`);
    const bytes = Buffer.from(await response.arrayBuffer());
    verify(bytes, asset.sha256);
    await writeFile(archive, bytes);
    return bytes;
  }
}

export async function readReleaseFfmpeg(directory) {
  return Promise.all(
    releaseFfmpegFiles.map(async (name) => {
      const bytes = await readFile(join(directory, name));
      if (!bytes.length) throw new Error(`Empty release FFmpeg file: ${name}`);
      return {
        path: name.startsWith('bin/') ? name.slice(4) : `ffmpeg-distribution/${name}`,
        bytes,
      };
    }),
  );
}

export async function prepare() {
  if (process.platform !== 'win32' || process.arch !== 'x64')
    throw new Error('Bundled online tools currently target Windows x64.');
  const root = resolve(dirname(fileURLToPath(import.meta.url)), '../..');
  const lockBytes = await readFile(join(root, 'tools/online/artifacts.lock.json'));
  const source = join(root, 'tools/newpipe/ResonanceBridge.java');
  const extractor = join(root, 'tools/newpipe/shared/ResonanceExtractor.java');
  const ffmpegDirectory = process.env.RESONANCE_RELEASE_FFMPEG_DIR;
  const releaseFfmpeg = ffmpegDirectory ? await readReleaseFfmpeg(ffmpegDirectory) : null;
  const fingerprint = digest(
    Buffer.concat([
      lockBytes,
      ...(await Promise.all(potInputs.map((path) => readFile(path)))),
      await readFile(source),
      await readFile(extractor),
      await readFile(fileURLToPath(import.meta.url)),
      await readFile(join(root, 'tools/online/THIRD_PARTY.md')),
      ...(releaseFfmpeg ?? []).map(({ bytes }) => Buffer.from(digest(bytes))),
    ]),
  );
  const output = join(root, 'src-tauri/resources/online');
  try {
    if ((await readFile(join(output, 'ready'), 'utf8')) === fingerprint) {
      for (const path of [
        'directml/DirectML.dll',
        'directml/onnxruntime.dll',
        'directml/onnxruntime_providers_shared.dll',
        'yt-dlp.exe',
        'pot-plugins/pot/yt_dlp_plugins/extractor/resonance_pot.py',
        'pot/node.exe',
        'pot/server/build/generate_once.js',
        'pot/server/node_modules/canvas/build/Release/canvas.node',
        'deno.exe',
        'ffmpeg.exe',
        'ffprobe.exe',
        'jre/bin/java.exe',
        'newpipe/ResonanceBridge.class',
        'newpipe/resonance/youtube/ResonanceExtractor.class',
      ])
        await access(join(output, path));
      console.log('Bundled online tools ready.');
      return;
    }
  } catch {
    /* Prepare missing or changed dependencies. */
  }
  const lock = JSON.parse(lockBytes);
  const cache = join(root, '.online-tools-cache');
  await mkdir(join(cache, 'downloads'), { recursive: true });
  await mkdir(join(output, 'newpipe/lib'), { recursive: true });
  for (const asset of lock.assets) {
    if (asset.name === 'yt-dlp' || (asset.name === 'ffmpeg.zip' && releaseFfmpeg)) continue;
    const bytes = await fetchVerifiedAsset(join(cache, 'downloads'), asset);
    if (asset.name.endsWith('.jar')) {
      await writeFile(join(output, 'newpipe/lib', asset.name), bytes);
    } else if (asset.name.endsWith('.exe')) {
      await writeFile(join(output, asset.name), bytes);
    } else if (asset.name.endsWith('.txt')) {
      await writeFile(join(output, asset.name), bytes);
    } else {
      const extracted = join(cache, asset.sha256);
      await mkdir(extracted, { recursive: true });
      const archive = join(cache, 'downloads', asset.name);
      validateEntries(await run('tar', ['-tf', archive]));
      if (asset.name.endsWith('.nupkg')) {
        const ort = asset.name === 'ort-dml.nupkg';
        const files = ort
          ? [
              'runtimes/win-x64/native/onnxruntime.dll',
              'runtimes/win-x64/native/onnxruntime_providers_shared.dll',
              'LICENSE',
              'ThirdPartyNotices.txt',
            ]
          : [
              'bin/x64-win/DirectML.dll',
              'LICENSE.txt',
              'LICENSE-CODE.txt',
              'ThirdPartyNotices.txt',
            ];
        const directory = join(output, 'directml');
        await mkdir(directory, { recursive: true });
        await run('tar', ['-xf', archive, '-C', extracted, ...files]);
        for (const file of files) {
          const name = file.endsWith('.dll') ? file.split('/').pop() : asset.name + '-' + file;
          await cp(join(extracted, file), join(directory, name));
        }
        continue;
      }
      await run('tar', ['-xf', archive, '-C', extracted]);
      const entries = await readdir(extracted);
      if (asset.name === 'deno.zip')
        await cp(join(extracted, 'deno.exe'), join(output, 'deno.exe'));
      if (asset.name === 'jre.zip')
        await cp(
          join(
            extracted,
            entries.find((x) => x.startsWith('jdk-')),
          ),
          join(output, 'jre'),
          { recursive: true },
        );
      if (asset.name === 'ffmpeg.zip') {
        const folder = join(
          extracted,
          entries.find((x) => x.startsWith('ffmpeg-')),
        );
        for (const exe of ['ffmpeg.exe', 'ffprobe.exe'])
          await cp(join(folder, 'bin', exe), join(output, exe));
        const distribution = join(output, 'ffmpeg-distribution');
        await rm(distribution, { recursive: true, force: true });
        await cp(folder, distribution, {
          recursive: true,
          filter: (p) => !p.includes(`${join('bin', '')}`),
        });
      }
    }
  }
  if (releaseFfmpeg) {
    const distribution = join(output, 'ffmpeg-distribution');
    await rm(distribution, { recursive: true, force: true });
    await mkdir(distribution, { recursive: true });
    for (const { path, bytes } of releaseFfmpeg) {
      await writeFile(join(output, path), bytes);
    }
  }
  const jdk = process.env.JAVA_HOME;
  await run(jdk ? join(jdk, 'bin/javac.exe') : 'javac', [
    '--release',
    '17',
    '-encoding',
    'UTF-8',
    '-cp',
    join(output, 'newpipe/lib/*'),
    '-d',
    join(output, 'newpipe'),
    source,
    extractor,
  ]);
  await cp(source, join(output, 'newpipe/ResonanceBridge.java'));
  await cp(extractor, join(output, 'newpipe/ResonanceExtractor.java'));
  await cp(join(root, 'tools/online/THIRD_PARTY.md'), join(output, 'THIRD_PARTY.md'));
  await writeFile(join(output, 'artifacts.lock.json'), lockBytes);
  const bridgeVersion = await run(join(output, 'jre/bin/java.exe'), [
    '-cp',
    `${join(output, 'newpipe')};${join(output, 'newpipe/lib/*')}`,
    'ResonanceBridge',
    'version',
  ]);
  const ytDlpVersion = await run(join(output, 'yt-dlp.exe'), ['--ignore-config', '--version']);
  const denoVersion = await run(join(output, 'deno.exe'), ['--version']);
  const actual = {
    ytDlp: ytDlpVersion.trim(),
    newpipe: bridgeVersion.split(' ')[1],
    deno: denoVersion.split(' ')[1],
  };
  for (const [tool, version] of Object.entries(actual)) {
    if (lock.versions[tool] !== version) {
      throw new Error(`Expected ${tool} ${lock.versions[tool]}, found ${version}`);
    }
  }
  await preparePot(join(cache, 'pot'), output, 'windows');
  await writeFile(join(output, 'ready'), fingerprint);
  console.log('Bundled yt-dlp, Deno, FFmpeg and NewPipe + Java ready.');
}
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) await prepare();
