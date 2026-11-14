import { test } from 'node:test';
import assert from 'node:assert/strict';
import { mkdtemp, writeFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { assertIsolatedTestExecutable } from './native-profile.mjs';

test('native measurement refuses executables without compiled profile isolation', async () => {
  const root = await mkdtemp(join(tmpdir(), 'resonance-binary-guard-'));
  const path = join(root, 'app.exe');
  try {
    await writeFile(path, 'production executable');
    await assert.rejects(assertIsolatedTestExecutable(path), /test-tools/);
    await writeFile(path, 'RESONANCE_TEST_PROFILE');
    await assert.rejects(assertIsolatedTestExecutable(path), /test-tools/);
    await writeFile(path, 'RESONANCE_TEST_PROFILE\0com.virya.resonance-test-');
    await assertIsolatedTestExecutable(path);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
