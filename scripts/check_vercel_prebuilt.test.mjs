import assert from 'node:assert/strict';
import {chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {test} from 'node:test';
import {assertStandaloneNativeOutput} from './check_vercel_prebuilt.mjs';

function fixture(t, config = {runtime: 'executable', handler: 'executable'}) {
  const output = mkdtempSync(join(tmpdir(), 'comicpile-prebuilt-'));
  t.after(() => rmSync(output, {recursive: true, force: true}));
  const func = join(output, 'functions/api/native_api.rs.func');
  mkdirSync(func, {recursive: true});
  mkdirSync(join(output, 'static'));
  writeFileSync(join(output, 'config.json'), '{}');
  writeFileSync(join(output, 'static/index.html'), '<html></html>');
  writeFileSync(join(func, '.vc-config.json'), JSON.stringify(config));
  const executable = join(func, 'executable');
  const header = Buffer.alloc(20);
  header.set([0x7f, 0x45, 0x4c, 0x46, 2, 1]);
  header.writeUInt16LE(62, 18);
  writeFileSync(executable, header, {mode: 0o755});
  return {output, executable};
}

test('accepts a materialized native executable with static output', t => {
  const {output, executable} = fixture(t);
  assert.equal(assertStandaloneNativeOutput(output), executable);
});

test('rejects Vercel filePathMap instead of a standalone function', t => {
  const {output, executable} = fixture(t, {runtime: 'executable', handler: 'executable',
    filePathMap: {executable: 'target/x86_64-unknown-linux-gnu/release/native_api'}});
  rmSync(executable);
  assert.throws(() => assertStandaloneNativeOutput(output), /filePathMap/);
});

test('rejects missing, non-executable and non-ELF handlers', t => {
  const {output, executable} = fixture(t);
  chmodSync(executable, 0o644);
  assert.throws(() => assertStandaloneNativeOutput(output), /executable file/);
  chmodSync(executable, 0o755);
  writeFileSync(executable, Buffer.alloc(20));
  assert.throws(() => assertStandaloneNativeOutput(output), /ELF binary/);
  rmSync(executable);
  assert.throws(() => assertStandaloneNativeOutput(output), /ENOENT/);
});

test('rejects unexpected runtime and missing frontend', t => {
  const {output} = fixture(t, {runtime: 'nodejs24.x', handler: 'executable'});
  assert.throws(() => assertStandaloneNativeOutput(output), /exactly one executable/);
  rmSync(join(output, 'static/index.html'));
  assert.throws(() => assertStandaloneNativeOutput(output), /ENOENT/);
});
