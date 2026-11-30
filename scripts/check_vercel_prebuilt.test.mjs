import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname } from 'node:path';
import { test } from 'node:test';
import { verifyPrebuilt } from './check_vercel_prebuilt.mjs';

function fixture(t, config, binaryPath, { mode = 0o755, valid = true } = {}) {
  const root = mkdtempSync(join(tmpdir(), 'comicpile-prebuilt-'));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const output = join(root, '.vercel/output');
  const func = join(output, 'functions/api/native_api.rs.func');
  mkdirSync(func, { recursive: true });
  mkdirSync(join(output, 'static'), { recursive: true });
  writeFileSync(join(output, 'config.json'), '{}');
  writeFileSync(join(output, 'static/index.html'), '<html></html>');
  writeFileSync(join(func, '.vc-config.json'), JSON.stringify(config));
  if (binaryPath) {
    const binary = join(root, binaryPath);
    mkdirSync(dirname(binary), { recursive: true });
    const header = Buffer.alloc(64);
    if (valid) {
      Buffer.from([0x7f, 0x45, 0x4c, 0x46, 2, 1]).copy(header);
      header.writeUInt16LE(62, 18);
    }
    writeFileSync(binary, header, { mode });
  }
  return root;
}
const config = { runtime: 'executable', handler: 'executable' };
const local = '.vercel/output/functions/api/native_api.rs.func/executable';
const mapped = 'target/x86_64-unknown-linux-gnu/release/native_api';
const mappedConfig = { ...config, filePathMap: { executable: mapped } };

test('accepts Vercel CLI FileFsRef mapping without a copied function binary', t => {
  const root = fixture(t, mappedConfig, mapped);
  assert.deepEqual(verifyPrebuilt(root), [join(root, mapped)]);
});
test('accepts a materialized executable', t => {
  const root = fixture(t, config, local);
  assert.deepEqual(verifyPrebuilt(root), [join(root, local)]);
});
test('rejects missing mapped binary even if a local executable exists', t => {
  assert.throws(() => verifyPrebuilt(fixture(t, mappedConfig, local)), /ENOENT/);
});
test('rejects non-executable and non-ELF files', t => {
  assert.throws(() => verifyPrebuilt(fixture(t, mappedConfig, mapped, { mode: 0o644 })), /EACCES/);
  assert.throws(() => verifyPrebuilt(fixture(t, mappedConfig, mapped, { valid: false })), /ELF/);
});
test('rejects unrelated executable files without a Rust runtime config', t => {
  assert.throws(() => verifyPrebuilt(fixture(t, { runtime: 'nodejs24.x', handler: 'index.js' }, local)), /no executable Rust function/);
});

test('rejects malformed mapped paths', t => {
  for (const executable of ['', null, 42]) {
    const root = fixture(t, { ...config, filePathMap: { executable } }, local);
    assert.throws(() => verifyPrebuilt(root));
  }
});
