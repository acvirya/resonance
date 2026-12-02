import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { delimiter, join } from 'node:path';
import test from 'node:test';

const supported = ['win32', 'linux'].includes(process.platform);
const pathVariable = process.platform === 'win32' ? 'PATH' : 'LD_LIBRARY_PATH';

test('Tauri dev discovers local extraction resources and preserves an explicit model path', {
  skip: !supported,
}, (t) => {
  const root = mkdtempSync(join(tmpdir(), 'resonance-tauri-launch-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const launcher = join(root, 'tools', 'tauri.mjs');
  const cli = join(root, 'node_modules', '@tauri-apps', 'cli');
  const models = join(root, '.svelte-kit', 'recommendation-package');
  const cuda = join(root, '.svelte-kit', 'recommendation-cuda-runtime');
  mkdirSync(join(root, 'tools'));
  mkdirSync(cli, { recursive: true });
  copyFileSync(new URL('./tauri.mjs', import.meta.url), launcher);
  writeFileSync(join(cli, 'tauri.js'), `console.log(JSON.stringify({
    args: process.argv.slice(2),
    models: process.env.RESONANCE_MERT_PACKAGE,
    searchPath: process.env.${pathVariable},
  }));`);

  const originalPath = join(root, 'original-runtime');
  const run = (args, env = {}) => JSON.parse(execFileSync(process.execPath, [launcher, ...args], {
    env: { SystemRoot: process.env.SystemRoot ?? '', [pathVariable]: originalPath, ...env },
    windowsHide: true,
    encoding: 'utf8',
  }));

  assert.deepEqual(run(['dev']), { args: ['dev'], searchPath: originalPath });
  mkdirSync(models, { recursive: true });
  mkdirSync(cuda);
  writeFileSync(join(models, 'probes.json'), '{}');

  const searchPath = [cuda, originalPath].join(delimiter);
  assert.deepEqual(run(['dev', '--no-watch']), { args: ['dev', '--no-watch'], models, searchPath });
  const custom = join(root, 'custom-models');
  assert.equal(run(['dev'], { RESONANCE_MERT_PACKAGE: custom }).models, custom);
  assert.deepEqual(run(['build']), { args: ['build'], searchPath: originalPath });
});
