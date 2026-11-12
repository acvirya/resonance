import { spawn } from 'node:child_process';
import { cp, rm } from 'node:fs/promises';
import { resolve, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createFrontendWorkspace } from './frontend-workspace.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
const task = process.argv[2];
if (!['check', 'build', 'browser'].includes(task))
  throw new Error('Expected check, build or browser');
const workspace = await createFrontendWorkspace(root);
let child;
function run(tool, args = []) {
  return new Promise((resolve, reject) => {
    child = spawn(process.execPath, [join(root, 'node_modules', tool), ...args], {
      cwd: workspace.path,
      stdio: 'inherit',
      env: { ...process.env, RESONANCE_VERIFY: '1' },
    });
    child.on('error', reject);
    child.on('exit', (code, signal) => {
      child = undefined;
      if (code === 0) resolve();
      else reject(new Error(`${task} exited with ${signal ?? code}`));
    });
  });
}
let stopping = false;
for (const signal of ['SIGINT', 'SIGTERM'])
  process.on(signal, () => {
    stopping = true;
    child?.kill(signal);
  });
try {
  if (task === 'check') {
    await run('@sveltejs/kit/svelte-kit.js', ['sync']);
    await run('svelte-check/bin/svelte-check', ['--tsconfig', './tsconfig.json']);
  } else if (task === 'build') {
    await run('vite/bin/vite.js', ['build']);
    // Publish only successful output. This directory is ignored by the dev watcher.
    const output = resolve(root, 'build');
    if (output !== join(root, 'build')) throw new Error('Invalid build output');
    await rm(output, { recursive: true, force: true });
    await cp(join(workspace.path, 'build'), output, { recursive: true });
  } else {
    await run('vite/bin/vite.js', ['dev', '--host', '127.0.0.1', '--port', '1422']);
  }
} catch (error) {
  if (!stopping) {
    console.error(error.message);
    process.exitCode = 1;
  }
} finally {
  await workspace.dispose();
}
