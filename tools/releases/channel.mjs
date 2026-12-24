import { createHash } from 'node:crypto';
import { createReadStream } from 'node:fs';
import { readFile, writeFile, mkdir, stat } from 'node:fs/promises';
import { resolve, dirname, basename } from 'node:path';
import { pathToFileURL } from 'node:url';

export function version(value) {
  const numeric = '(?:0|[1-9]\\d*)';
  const identifier = `(?:${numeric}|\\d*[a-zA-Z-][\\da-zA-Z-]*)`;
  const pattern = new RegExp(
    `^${numeric}\\.${numeric}\\.${numeric}(?:-${identifier}(?:\\.${identifier})*)?$`,
  );
  if (typeof value !== 'string' || value.trim() !== value || !pattern.test(value))
    throw new Error('A release semver is required');
  return value;
}
function https(value) {
  const url = new URL(value);
  if (url.protocol !== 'https:' || url.username || url.password) throw new Error('HTTPS required');
  return url.href;
}
function stagingFeed(endpoint) {
  const url = new URL(https(endpoint));
  if (!url.pathname.endsWith('/latest.json') || url.search || url.hash)
    throw new Error('The staging feed must end with /latest.json and have no query or fragment');
  return url;
}
export function releaseConfig(key, releaseVersion, endpoint, signing) {
  const decoded = Buffer.from(key ?? '', 'base64')
    .toString('utf8')
    .trim()
    .split(/\r?\n/);
  if (
    decoded.length !== 2 ||
    !decoded[0].startsWith('untrusted comment:') ||
    Buffer.from(decoded[1], 'base64').length !== 42
  )
    throw new Error('Set RESONANCE_UPDATE_PUBLIC_KEY to the Tauri public key, never a private key');
  const updater = { pubkey: key.trim(), requireSignedVersion: true };
  if (endpoint) updater.endpoints = [stagingFeed(endpoint).href];
  const bundle = { createUpdaterArtifacts: true, targets: ['nsis'] };
  if (signing) {
    const { thumbprint, selfSigned } = signing;
    if (!/^[0-9A-F]{40}$/i.test(thumbprint ?? ''))
      throw new Error('A Windows signing certificate thumbprint is required');
    bundle.windows = { certificateThumbprint: thumbprint, digestAlgorithm: 'sha256' };
    if (!selfSigned) {
      bundle.windows.timestampUrl = 'http://timestamp.digicert.com';
      bundle.windows.tsp = true;
    }
  }
  return {
    version: version(releaseVersion),
    bundle,
    plugins: { updater },
  };
}
export function taggedVersion(tag, versions) {
  if (!tag?.startsWith('v')) throw new Error('A v-prefixed release tag is required');
  const expected = version(tag.slice(1));
  for (const [file, actual] of Object.entries(versions)) {
    if (actual !== expected) throw new Error(`${file} version must match ${tag}`);
  }
  return expected;
}
export function androidReleaseConfig(releaseVersion, versionCode) {
  if (!/^[1-9]\d*$/.test(versionCode ?? '') || Number(versionCode) > 2_100_000_000)
    throw new Error('A positive Android version code up to 2100000000 is required');
  return {
    version: version(releaseVersion),
    bundle: { android: { versionCode: Number(versionCode) } },
  };
}
export function manifest(releaseVersion, artifactUrl, signature, notes = '') {
  version(releaseVersion);
  const decoded = Buffer.from(signature.trim(), 'base64').toString('utf8');
  const signedVersion = /(?:^|\n)trusted comment:[^\n]*\tversion:([^\s]+)/.exec(decoded)?.[1];
  if (signedVersion !== releaseVersion)
    throw new Error('Signature must bind this exact app version');
  return {
    version: releaseVersion,
    notes,
    pub_date: new Date().toISOString(),
    platforms: { 'windows-x86_64': { url: https(artifactUrl), signature: signature.trim() } },
  };
}
async function publishJson(path, value) {
  await mkdir(dirname(path), { recursive: true });
  // Release preparation is exclusive: never overwrite a reviewed output accidentally.
  await writeFile(path, JSON.stringify(value, null, 2) + '\n', { flag: 'wx' });
}
export async function checksums(paths) {
  if (!paths.length) throw new Error('Pass at least one artifact');
  const artifacts = new Map();
  for (const path of paths) {
    const name = basename(path);
    if (!/^[\w .-]+$/.test(name) || artifacts.has(name))
      throw new Error('Artifact names must be unique and safe for checksum files');
    if (!(await stat(path)).isFile()) throw new Error('Only files can be checksummed');
    artifacts.set(name, path);
  }
  const lines = [];
  for (const name of [...artifacts.keys()].sort()) {
    const hash = createHash('sha256');
    for await (const chunk of createReadStream(artifacts.get(name))) hash.update(chunk);
    lines.push(`${hash.digest('hex')}  ${name}`);
  }
  return lines.join('\n') + '\n';
}
async function main() {
  const [action, releaseVersion, artifact, baseUrl, output, notesPath] = process.argv.slice(2);
  if (action === 'config') {
    const destination = resolve(artifact ?? '.svelte-kit/release-config.json');
    const thumbprint = process.env.RESONANCE_WINDOWS_CERTIFICATE_THUMBPRINT;
    const selfSigned = process.env.RESONANCE_WINDOWS_SELF_SIGNED === 'true';
    await publishJson(
      destination,
      releaseConfig(
        process.env.RESONANCE_UPDATE_PUBLIC_KEY,
        releaseVersion,
        process.env.RESONANCE_UPDATE_ENDPOINT,
        thumbprint || selfSigned ? { thumbprint, selfSigned } : undefined,
      ),
    );
    console.log(destination);
  } else if (action === 'manifest') {
    if (!artifact || !baseUrl || !output)
      throw new Error('manifest VERSION ARTIFACT HTTPS_ASSET_BASE|--staging-feed OUTPUT');
    if (!artifact.endsWith('.exe')) throw new Error('Expected the signed Windows NSIS installer');
    if (!(await stat(artifact)).isFile()) throw new Error('Expected an installer file');
    const signature = await readFile(artifact + '.sig', 'utf8');
    const assetDirectory =
      baseUrl === '--staging-feed'
        ? stagingFeed(process.env.RESONANCE_UPDATE_ENDPOINT)
        : baseUrl.replace(/\/?$/, '/');
    await publishJson(
      resolve(output),
      manifest(
        releaseVersion,
        new URL(encodeURIComponent(basename(artifact)), assetDirectory).href,
        signature,
        notesPath ? await readFile(notesPath, 'utf8') : '',
      ),
    );
    console.log(resolve(output));
  } else if (action === 'android-manifest') {
    if (!baseUrl || !/-beta\.[1-9]\d*$/.test(version(releaseVersion)))
      throw new Error('android-manifest BETA_VERSION ARM64_APK OUTPUT');
    if (basename(artifact) !== `Resonance_${releaseVersion}_arm64.apk` || !(await stat(artifact)).size)
      throw new Error('Expected the matching ARM64 APK');
    await publishJson(resolve(baseUrl), { version: releaseVersion });
  } else if (action === 'android-config') {
    await publishJson(resolve(baseUrl), androidReleaseConfig(releaseVersion, artifact));
  } else if (action === 'check-tag') {
    const files = ['package.json', 'package-lock.json', 'src-tauri/tauri.conf.json'];
    const versions = Object.fromEntries(
      await Promise.all(
        files.map(async (path) => [path, JSON.parse(await readFile(path, 'utf8')).version]),
      ),
    );
    versions['src-tauri/Cargo.toml'] = /^version\s*=\s*"([^"]+)"/m.exec(
      await readFile('src-tauri/Cargo.toml', 'utf8'),
    )?.[1];
    console.log(taggedVersion(releaseVersion, versions));
  } else if (action === 'checksums') {
    await writeFile(resolve(releaseVersion), await checksums(process.argv.slice(4)), {
      flag: 'wx',
    });
  } else throw new Error('Use config, android-config, android-manifest, check-tag, manifest or checksums');
}
if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href)
  main().catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
  });
