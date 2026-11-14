import { readFile } from 'node:fs/promises';

/** Refuse production executables before launching: they ignore the isolated profile. */
export async function assertIsolatedTestExecutable(executable) {
  const binary = await readFile(executable);
  if (
    !binary.includes(Buffer.from('RESONANCE_TEST_PROFILE')) ||
    !binary.includes(Buffer.from('com.virya.resonance-test-'))
  )
    throw new Error('Native measurement requires an executable built with --features test-tools');
}
