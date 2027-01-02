import { readFile } from 'node:fs/promises';
import { pathToFileURL } from 'node:url';

const github = (repo) => `https://api.github.com/repos/${repo}/releases/latest`;
const maven = 'https://repo.maven.apache.org/maven2/io/github/junkfood02/youtubedl-android/library/maven-metadata.xml';

async function latest(url) {
  const headers = {};
  if (url.startsWith('https://api.github.com/') && process.env.GH_TOKEN) {
    headers.authorization = `Bearer ${process.env.GH_TOKEN}`;
  }
  const response = await fetch(url, { headers, signal: AbortSignal.timeout(20000) });
  if (!response.ok) throw new Error(`${url} returned HTTP ${response.status}`);
  if (url === maven) return (await response.text()).match(/<release>([^<]+)<\/release>/)?.[1];
  const data = await response.json();
  return data.tag_name?.replace(/^v/, '') ?? data.info?.version;
}

export async function checkReleases(readLatest = latest) {
  const read = (file) => readFile(new URL(file, import.meta.url), 'utf8');
  const lock = JSON.parse(await read('./artifacts.lock.json'));
  const plugins = JSON.parse(await read('./pot.lock.json'));
  const gradle = await read('../../src-tauri/gen/android/app/build.gradle.kts');
  const wheel = (name) => plugins.find((asset) => asset.name.startsWith(name + '-'))?.name.split('-')[1];
  const checks = [
    ['yt-dlp', lock.versions.ytDlp, github('yt-dlp/yt-dlp')],
    ['NewPipeExtractor', lock.versions.newpipe, github('TeamNewPipe/NewPipeExtractor')],
    ['Deno', lock.versions.deno, github('denoland/deno')],
    ['youtubedl-android', gradle.match(/youtubedl-android:library:([^"]+)"/)?.[1], maven],
    ['BgUtils', wheel('bgutil_ytdlp_pot_provider'), 'https://pypi.org/pypi/bgutil-ytdlp-pot-provider/json'],
    ['WPC', wheel('yt_dlp_getpot_wpc'), 'https://pypi.org/pypi/yt-dlp-getpot-wpc/json'],
  ];
  for (const name of ['yt-dlp', 'yt-dlp.exe']) {
    const asset = lock.assets.find((entry) => entry.name === name);
    const expected = `https://github.com/yt-dlp/yt-dlp/releases/download/${lock.versions.ytDlp}/${name}`;
    if (asset?.url !== expected) throw new Error(`${name} does not match the locked yt-dlp release`);
  }
  const results = await Promise.allSettled(checks.map(async ([name, pin, url]) => {
    const version = await readLatest(url);
    if (!pin || !version) throw new Error(`Missing version for ${name}`);
    if (pin !== version) throw new Error(`${name} pinned at ${pin}, latest stable is ${version}`);
    return `${name} ${version}`;
  }));
  const errors = results.filter((result) => result.status === 'rejected');
  if (errors.length) {
    throw new Error(errors.map((result) => result.reason.message).join('\n'));
  }
  return results.map((result) => result.value);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  console.log((await checkReleases()).join('\n'));
}
