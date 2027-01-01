import { access, cp, mkdir, readFile, rename, rm, writeFile } from 'node:fs/promises';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { fetchVerifiedAsset, run, validateEntries } from './prepare.mjs';

const directory = dirname(fileURLToPath(import.meta.url));
const lock = join(directory, 'pot.lock.json');
const adapter = join(directory, 'resonance_pot.py');
export const potInputs = [lock, adapter, fileURLToPath(import.meta.url)];

async function unpack(archive, target, extra = []) {
  validateEntries(await run('tar', ['-tf', archive]));
  await mkdir(target, { recursive: true });
  await run('tar', ['-xf', archive, '-C', target, ...extra]);
}

async function buildScript(cache, runtime) {
  const server = join(runtime, 'server');
  await unpack(join(cache, 'bgutil.tar.gz'), runtime, ['--strip-components=1']);
  const npm =
    process.env.npm_execpath ?? join(dirname(process.execPath), 'node_modules/npm/bin/npm-cli.js');
  const install = (args) =>
    run(process.execPath, [
      npm,
      ...args,
      '--ignore-scripts',
      '--no-audit',
      '--no-fund',
      '--prefix',
      server,
    ]);
  await install(['ci']);
  await run(process.execPath, [join(server, 'node_modules/typescript/bin/tsc'), '-p', server]);
  await install(['prune', '--omit=dev']);
  await unpack(join(cache, 'canvas.tar.gz'), join(server, 'node_modules/canvas'));
  for (const file of ['node.exe', 'NODE-LICENSE.txt']) {
    await cp(join(cache, file), join(runtime, file));
  }
  const version = await run(join(runtime, 'node.exe'), [
    join(server, 'build/generate_once.js'),
    '--version',
  ]);
  const manifest = JSON.parse(await readFile(join(server, 'package.json'), 'utf8'));
  if (version.trim() !== manifest.version) throw new Error('Invalid BgUtils script version');
  // Ship only the compiled script and its production dependencies.
  await rm(join(server, 'src'), { recursive: true, force: true });
}

export async function preparePot(cache, output, platform) {
  const desktop = platform === 'windows';
  const plugins = join(output, 'pot-plugins/pot');
  const runtime = join(output, 'pot');
  const assets = JSON.parse(await readFile(lock, 'utf8'));
  await mkdir(cache, { recursive: true });
  await rm(plugins, { force: true, recursive: true });
  for (const asset of assets) {
    const provider = /^(bgutil_ytdlp_pot_provider|yt_dlp_getpot_wpc)-/.test(asset.name);
    if (!desktop && !provider) continue;
    await fetchVerifiedAsset(cache, asset);
    if (asset.name.endsWith('.whl')) await unpack(join(cache, asset.name), plugins);
  }
  const extractors = join(plugins, 'yt_dlp_plugins/extractor');
  await rm(join(extractors, 'getpot_bgutil_http.py'));
  await cp(adapter, join(extractors, 'resonance_pot.py'));
  await cp(lock, join(plugins, 'pot.lock.json'));
  await access(join(extractors, 'getpot_bgutil_script.py'));
  // Load WPC only through the adapter, after the platform and dependency checks.
  await rename(join(extractors, 'getpot_wpc.py'), join(plugins, 'getpot_wpc.py'));
  if (!desktop) return;

  // nodriver's published wheel contains a non-UTF-8 character in a comment.
  const network = join(plugins, 'nodriver/cdp/network.py');
  const source = await readFile(network, 'latin1');
  await writeFile(network, source.replaceAll('\xb1Inf', '+/-Inf'), 'latin1');
  await rm(runtime, { recursive: true, force: true });
  await buildScript(resolve(cache), resolve(runtime));
}
