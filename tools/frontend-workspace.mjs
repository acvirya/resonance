import { cp, mkdir, mkdtemp, symlink, rm, readdir, readFile, writeFile } from 'node:fs/promises';
import { resolve, join, relative, isAbsolute } from 'node:path';

const inputs = [
  'src',
  'static',
  'tests',
  'tools',
  'package.json',
  'package-lock.json',
  'svelte.config.js',
  'vite.config.js',
  'tsconfig.json',
];

function checkedPath(parent, name) {
  const path = resolve(parent, name);
  const within = relative(parent, path);
  if (!within || within.startsWith('..') || isAbsolute(within))
    throw new Error('Invalid verification workspace');
  return path;
}

async function cleanAbandoned(parent) {
  // Playwright force-terminates the server tree on Windows; its finally may never run.
  for (const entry of await readdir(parent, { withFileTypes: true })) {
    if (!entry.isDirectory() || entry.isSymbolicLink() || !entry.name.startsWith('run-')) continue;
    const path = checkedPath(parent, entry.name);
    try {
      const { pid } = JSON.parse(await readFile(join(path, 'owner.json'), 'utf8'));
      if (!Number.isSafeInteger(pid) || pid <= 0) continue;
      try {
        process.kill(pid, 0);
      } catch (error) {
        if (error.code === 'ESRCH') await rm(path, { recursive: true, force: true });
      }
    } catch {
      // A concurrent creator or cleaner can have an incomplete/already removed directory.
    }
  }
}

/** Separate generated files and dependency optimization from the running Tauri dev server. */
export async function createFrontendWorkspace(root) {
  const parent = resolve(root, '.svelte-kit', 'verification');
  await mkdir(parent, { recursive: true });
  await cleanAbandoned(parent);
  const workspace = await mkdtemp(join(parent, 'run-'));
  checkedPath(parent, workspace);
  try {
    await writeFile(join(workspace, 'owner.json'), JSON.stringify({ pid: process.pid }));
    await Promise.all(
      inputs.map((name) => cp(join(root, name), join(workspace, name), { recursive: true })),
    );
    await symlink(resolve(root, 'node_modules'), join(workspace, 'node_modules'), 'junction');
    return {
      path: workspace,
      async dispose() {
        await rm(workspace, { recursive: true, force: true });
      },
    };
  } catch (error) {
    await rm(workspace, { recursive: true, force: true });
    throw error;
  }
}
