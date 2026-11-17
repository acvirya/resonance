import { readFile, writeFile, mkdir } from 'node:fs/promises';
import { resolve, dirname, basename } from 'node:path';
import { pathToFileURL } from 'node:url';

function version(value) {
  if (!/^\d+\.\d+\.\d+(?:-[\da-zA-Z.-]+)?$/.test(value ?? ''))
    throw new Error('A release semver is required');
  return value;
}
function https(value) {
  const url = new URL(value);
  if (url.protocol !== 'https:' || url.username || url.password) throw new Error('HTTPS required');
  return url.href;
}
export function releaseConfig(key, releaseVersion) {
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
  return {
    version: version(releaseVersion),
    bundle: { createUpdaterArtifacts: true, targets: ['nsis'] },
    plugins: { updater: { pubkey: key.trim(), requireSignedVersion: true } },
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
async function main() {
  const [action, releaseVersion, artifact, baseUrl, output] = process.argv.slice(2);
  if (action === 'config') {
    const destination = resolve(artifact ?? '.svelte-kit/release-config.json');
    await publishJson(
      destination,
      releaseConfig(process.env.RESONANCE_UPDATE_PUBLIC_KEY, releaseVersion),
    );
    console.log(destination);
  } else if (action === 'manifest') {
    if (!artifact || !baseUrl || !output)
      throw new Error('manifest VERSION ARTIFACT HTTPS_ASSET_BASE OUTPUT');
    if (!artifact.endsWith('.exe')) throw new Error('Expected the signed Windows NSIS installer');
    await readFile(artifact); // Refuse manifests for absent installers.
    const signature = await readFile(artifact + '.sig', 'utf8');
    await publishJson(
      resolve(output),
      manifest(
        releaseVersion,
        new URL(encodeURIComponent(basename(artifact)), baseUrl.replace(/\/?$/, '/')).href,
        signature,
      ),
    );
    console.log(resolve(output));
  } else
    throw new Error(
      'Use config VERSION [OUTPUT] or manifest VERSION ARTIFACT HTTPS_ASSET_BASE OUTPUT',
    );
}
if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href)
  main().catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
  });
