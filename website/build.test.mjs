import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

test('the deployable website links to the published policy and includes its local assets', async (t) => {
  const output = await mkdtemp(join(tmpdir(), 'resonance-pages-'));
  t.after(() => rm(output, { force: true, recursive: true }));
  const builder = fileURLToPath(new URL('build.mjs', import.meta.url));
  execFileSync(process.execPath, [builder, output]);

  const publishUrl = new URL('https://acvirya.github.io/resonance/');
  const files = ['index.html', 'privacy/index.html'];
  const [home, policy] = await Promise.all(files.map((file) => readFile(join(output, file), 'utf8')));
  assert.match(home, /<h1>Resonance<\/h1>/);
  assert.match(home, /href="\.\/privacy\/">Privacy Policy<\/a>/);
  assert.match(policy, /<h1>Resonance Privacy Policy<\/h1>/);
  assert.match(policy, /Delete hidden app data/);
  assert.match(policy, /Google API Services User Data Policy/);

  for (const [index, html] of [home, policy].entries()) {
    const pageUrl = new URL(files[index], publishUrl);
    for (const [, target] of html.matchAll(/(?:href|src)="([^"]+)"/g)) {
      const link = new URL(target, pageUrl);
      if (link.origin !== publishUrl.origin) {
        assert.equal(link.protocol, 'https:');
        continue;
      }
      const relative = link.pathname.slice(publishUrl.pathname.length);
      const file = relative.endsWith('/') || !relative ? `${relative}index.html` : relative;
      assert.ok((await readFile(join(output, file))).length, target);
    }
  }

  const android = JSON.parse(await readFile(join(output, 'beta/android.json'), 'utf8'));
  assert.deepEqual(Object.keys(android), ['version']);
  assert.match(android.version, /^\d+\.\d+\.\d+-beta\.[1-9]\d*$/);

  const updaterJson = await readFile(join(output, 'beta/latest.json'), 'utf8');
  assert.equal(updaterJson, await readFile(new URL('beta/latest.json', import.meta.url), 'utf8'));
  const release = JSON.parse(updaterJson);
  assert.match(release.version, /^\d+\.\d+\.\d+-beta\.[1-9]\d*$/);
  const installer = release.platforms['windows-x86_64'];
  const url = new URL(installer.url);
  assert.equal(url.origin, 'https://github.com');
  assert.equal(
    url.pathname,
    `/acvirya/resonance/releases/download/v${release.version}/Resonance_${release.version}_x64-setup.exe`,
  );
  assert.ok(installer.signature.length);
});
