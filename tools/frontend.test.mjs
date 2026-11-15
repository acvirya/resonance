import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, mkdir, writeFile, readFile, rm, readdir, access } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { spawnSync } from 'node:child_process';
import { createFrontendWorkspace } from './frontend-workspace.mjs';

async function fixture() {
  const root = await mkdtemp(join(tmpdir(), 'resonance-verification-'));
  for (const name of ['src', 'static', 'tests', 'tools', 'node_modules']) {
    await mkdir(join(root, name));
    await writeFile(join(root, name, 'fixture.txt'), name);
  }
  for (const name of [
    'package.json',
    'package-lock.json',
    'svelte.config.js',
    'vite.config.js',
    'tsconfig.json',
  ])
    await writeFile(join(root, name), '{}');
  return root;
}

test('verification writes cannot change source, generated files or shared packages', async () => {
  const root = await fixture();
  try {
    const workspace = await createFrontendWorkspace(root);
    await writeFile(join(workspace.path, 'src', 'fixture.txt'), 'changed');
    await writeFile(join(workspace.path, 'tools', 'fixture.txt'), 'changed helper');
    await mkdir(join(workspace.path, '.svelte-kit'));
    await writeFile(join(workspace.path, '.svelte-kit', 'tsconfig.json'), '{}');
    assert.equal(await readFile(join(root, 'src', 'fixture.txt'), 'utf8'), 'src');
    assert.equal(await readFile(join(root, 'tools', 'fixture.txt'), 'utf8'), 'tools');
    assert.equal(
      await readFile(join(workspace.path, 'node_modules', 'fixture.txt'), 'utf8'),
      'node_modules',
    );
    await workspace.dispose();
    await assert.rejects(access(workspace.path));
    assert.equal(await readFile(join(root, 'node_modules', 'fixture.txt'), 'utf8'), 'node_modules');
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test('cleans force-terminated workspaces while preserving active verification jobs', async () => {
  const root = await fixture();
  try {
    const active = await createFrontendWorkspace(root);
    const parent = join(root, '.svelte-kit', 'verification');
    const abandoned = join(parent, 'run-abandoned');
    await mkdir(abandoned);
    const stopped = spawnSync(process.execPath, ['-e', '']);
    assert.equal(stopped.status, 0);
    await writeFile(join(abandoned, 'owner.json'), JSON.stringify({ pid: stopped.pid }));
    const next = await createFrontendWorkspace(root);
    await assert.rejects(access(abandoned));
    assert.equal((await readdir(parent)).length, 2);
    await active.dispose();
    await next.dispose();
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
