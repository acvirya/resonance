import { execFileSync } from 'node:child_process';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const pageSize = 16_384n;

export function checkElfAlignment(headers) {
  const segments = headers
    .split(/\r?\n/)
    .map((line) => line.trim().split(/\s+/))
    .filter(([type]) => type === 'LOAD' || type === 'GNU_RELRO')
    .map(([type, offset, address, , , memorySize, ...flagsAndAlignment]) => ({
      type,
      offset: BigInt(offset),
      address: BigInt(address),
      end: BigInt(address) + BigInt(memorySize),
      writable: flagsAndAlignment.slice(0, -1).join('').includes('W'),
      alignment: BigInt(flagsAndAlignment.at(-1)),
    }));
  const loads = segments.filter(({ type }) => type === 'LOAD');
  if (!loads.length) throw new Error('ELF has no load segments');
  if (
    loads.some(
      ({ alignment, address, offset }) =>
        alignment < pageSize || (address - offset) % pageSize !== 0n,
    )
  )
    throw new Error('ELF load segments are not aligned for 16 KB pages');

  for (const relro of segments.filter(({ type }) => type === 'GNU_RELRO')) {
    if (relro.end % pageSize === 0n) continue;
    const load = loads.find(({ address, end }) => address <= relro.address && end >= relro.end);
    if (!load || (load.writable && load.end !== relro.end)) {
      throw new Error('ELF RELRO leaves writable data in a protected 16 KB page');
    }
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  try {
    const [readelf, ...libraries] = process.argv.slice(2);
    if (!readelf || !libraries.length) throw new Error('Pass llvm-readelf and the APK libraries');
    for (const library of libraries) {
      try {
        checkElfAlignment(execFileSync(readelf, ['-Wl', library], { encoding: 'utf8' }));
      } catch (error) {
        throw new Error(`${library}: ${error.message}`);
      }
      console.log(`16 KB ELF alignment verified for ${library}`);
    }
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
