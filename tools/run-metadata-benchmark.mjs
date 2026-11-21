import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';

const [, , output] = process.argv;
if (!output)
  throw new Error('Usage: npm run benchmark:metadata:live -- path/to/new-predictions.json');
try {
  process.loadEnvFile();
} catch (error) {
  if (error.code !== 'ENOENT') throw error;
}
if (!process.env.OPENROUTER_API_KEY) throw new Error('OPENROUTER_API_KEY is required');
const target =
  process.platform === 'win32' && process.arch === 'x64'
    ? ['--target', 'x86_64-pc-windows-msvc']
    : [];
const result = spawnSync(
  'cargo',
  [
    'test',
    '--locked',
    '--manifest-path',
    'src-tauri/Cargo.toml',
    '--lib',
    ...target,
    'live_metadata_benchmark',
    '--',
    '--ignored',
    '--nocapture',
  ],
  {
    stdio: 'inherit',
    env: { ...process.env, RESONANCE_METADATA_BENCHMARK_OUTPUT: resolve(output) },
  },
);
if (result.error) throw result.error;
process.exitCode = result.status ?? 1;
