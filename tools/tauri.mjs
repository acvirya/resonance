import { existsSync, statSync } from 'node:fs';
import { delimiter, join } from 'node:path';
import { fileURLToPath } from 'node:url';

if (process.argv[2] === 'dev' && ['win32', 'linux'].includes(process.platform)) {
  const resources = fileURLToPath(new URL('../.svelte-kit/', import.meta.url));
  const models = join(resources, 'recommendation-package');
  const cuda = join(resources, 'recommendation-cuda-runtime');

  if (process.env.RESONANCE_MERT_PACKAGE === undefined && existsSync(join(models, 'probes.json'))) {
    process.env.RESONANCE_MERT_PACKAGE = models;
  }
  // Keep local CUDA libraries out of the installer and the machine's environment.
  if (statSync(cuda, { throwIfNoEntry: false })?.isDirectory()) {
    const key = process.platform === 'win32' ? 'PATH' : 'LD_LIBRARY_PATH';
    process.env[key] = [cuda, process.env[key]].filter(Boolean).join(delimiter);
  }
}

await import('@tauri-apps/cli/tauri.js');
