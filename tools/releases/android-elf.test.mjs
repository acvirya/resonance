import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkElfAlignment } from './android-elf.mjs';

const load = 'LOAD 0x001000 0x007000 0x007000 0x300 0x1500 RW 0x4000';
const alignedLoad = load.replace('0x001000', '0x003000');

test('requires native load segments with 16 KB alignment and matching offsets', () => {
  assert.throws(() => checkElfAlignment('Program Headers:'), /no load segments/);
  assert.throws(() => checkElfAlignment(load), /load segments are not aligned/);
  assert.throws(
    () => checkElfAlignment(alignedLoad.replace('0x4000', '0x1000')),
    /load segments are not aligned/,
  );
  checkElfAlignment(alignedLoad);
});

test('accepts RELRO that ends on a page boundary or occupies the rest of its segment', () => {
  checkElfAlignment(`${alignedLoad}\nGNU_RELRO 0x3000 0x7000 0x7000 0x300 0x1000 R 0x1`);
  checkElfAlignment(`${alignedLoad}\nGNU_RELRO 0x3000 0x7000 0x7000 0x300 0x1500 R 0x1`);
});

test('rejects RELRO with trailing writable data in the same page', () => {
  assert.throws(
    () => checkElfAlignment(`${alignedLoad}\nGNU_RELRO 0x3000 0x7000 0x7000 0x300 0x800 R 0x1`),
    /RELRO leaves writable data/,
  );
});
