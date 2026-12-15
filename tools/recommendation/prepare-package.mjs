import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import {
  copyFile,
  link,
  mkdir,
  readdir,
  readFile,
  rename,
  unlink,
  writeFile,
} from 'node:fs/promises';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const output = fileURLToPath(new URL('../../.svelte-kit/recommendation-package/', import.meta.url));
const [artifactDir, runtimeDir, noticeDir, ...flags] = process.argv.slice(2);
const cuda = flags[0] === '--cuda';
const moodArgs = flags.slice(Number(cuda));
const moodPath = moodArgs[0] === '--mood-probe' ? moodArgs[1] : undefined;
if (!artifactDir || !runtimeDir || !noticeDir || (moodArgs.length && (!moodPath || moodArgs.length !== 2))) {
  throw new Error(
    'Pass the MERT artifacts, ONNX Runtime libraries, and ONNX Runtime license folders, optionally followed by --cuda and --mood-probe <file>',
  );
}
if (!['win32', 'linux'].includes(process.platform)) {
  throw new Error('MERT packages are supported on Windows and Linux');
}

async function digest(path) {
  const hash = createHash('sha256');
  for await (const chunk of createReadStream(path)) hash.update(chunk);
  return hash.digest('hex');
}

const manifest = JSON.parse(await readFile(join(artifactDir, 'manifest.json'), 'utf8'));
const licenseDir = new URL('./licenses/', import.meta.url);
const licenses = JSON.parse(await readFile(new URL('artifact-licenses.json', licenseDir), 'utf8'));
const pins = {
  'mert-fp32.onnx': 'fc89af0ee940f3d27554df41e5926f4f9d83bff4564f514ecef8f6ab9516f9c6',
  'mert-fp16.onnx': '695fc067c671eea4242a75155bf82a5d6a3f3351e3154127b7eea1cdd87a128f',
  'probes.json': '1b331a9899c3ed8febfc3558ddd6dd8462ab885401052f0db43b94c0a14d7e13',
  'mood-probe.json': '7999a89b6832a3561409f0547a5dec64280cd1114b4d89a673bf92d95284f98f',
};
if (moodPath) manifest.mood = { file: 'mood-probe.json', sha256: pins['mood-probe.json'] };
const artifacts = [manifest.models.fp32, manifest.probes, ...(cuda ? [manifest.models.fp16] : []),
  ...(manifest.mood ? [manifest.mood] : [])];
const artifactInput = (file) => (file === 'mood-probe.json' && moodPath) || join(artifactDir, file);
for (const { file, sha256 } of artifacts) {
  if (pins[file] !== sha256 || (await digest(artifactInput(file))) !== sha256) {
    throw new Error(`MERT integrity check failed for ${file}`);
  }
}
// Older exports can be repackaged with the current notices without rebuilding the graphs.
delete manifest.license;
manifest.licenses = licenses;
const windows = process.platform === 'win32';
const libraries = [windows ? 'onnxruntime.dll' : 'libonnxruntime.so'];
if (cuda)
  libraries.push(
    windows ? 'onnxruntime_providers_cuda.dll' : 'libonnxruntime_providers_cuda.so',
    windows ? 'onnxruntime_providers_shared.dll' : 'libonnxruntime_providers_shared.so',
  );
const inputs = new Map([
  ...artifacts.map(({ file }) => [file, artifactInput(file)]),
  ...licenses.notices.map((file) => [file, fileURLToPath(new URL(file, licenseDir))]),
  ...libraries.map((file) => [file, join(runtimeDir, file)]),
  ...['LICENSE', 'ThirdPartyNotices.txt'].map((file) => [
    `onnxruntime-${file}`,
    join(noticeDir, file),
  ]),
  ['manifest.json', null],
]);
await mkdir(output, { recursive: true });
for (const [name, input] of inputs) {
  const temp = join(output, `${name}.prepare-${process.pid}`);
  try {
    if (input === null) {
      await writeFile(temp, `${JSON.stringify(manifest, null, 2)}\n`);
    } else {
      const path = resolve(input);
      try {
        await link(path, temp);
      } catch (error) {
        if (!['EXDEV', 'EPERM', 'ENOTSUP'].includes(error.code)) throw error;
        await copyFile(path, temp);
      }
    }
    await rename(temp, join(output, name));
  } finally {
    await unlink(temp).catch(() => {});
  }
}
// The resource directory belongs to this command. Remove optional CUDA files between builds.
for (const entry of await readdir(output, { withFileTypes: true })) {
  if (entry.isFile() && !inputs.has(entry.name)) await unlink(join(output, entry.name));
}
console.log(`Prepared ${cuda ? 'CUDA and CPU' : 'CPU'} MERT resources in ${output}`);
