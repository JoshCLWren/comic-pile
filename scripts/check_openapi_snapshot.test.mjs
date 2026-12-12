import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

import {REGENERATE_COMMAND, checkSnapshot, snapshotDiff} from './check_openapi_snapshot.mjs';
import {DEFAULT_OUTPUT, clientOpenapiSchema, renderOpenapiSchema} from './export_openapi_schema.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const contractsReady = ['v2-runtime', 'same-path-runtime'].every((name) =>
  fs.existsSync(path.join(root, `native/contracts/${name}.openapi.json`)),
);

const captureErrors = (fn) => {
  const errors = [];
  const original = console.error;
  console.error = (...args) => errors.push(args.join(' '));
  try {
    return {code: fn(), errors};
  } finally {
    console.error = original;
  }
};

test('snapshotDiff reports the first stale lines', () => {
  const diff = snapshotDiff('{\n  "a": 1\n}\n', '{\n  "a": 2\n}\n');
  assert.match(diff, /-2: {3}"a": 1/);
  assert.match(diff, /\+2: {3}"a": 2/);
});

test('a deliberately stale snapshot fails with the exact regeneration command', (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'openapi-drift-'));
  t.after(() => fs.rmSync(tmp, {recursive: true, force: true}));
  fs.mkdirSync(path.dirname(path.join(tmp, DEFAULT_OUTPUT)), {recursive: true});
  fs.writeFileSync(path.join(tmp, DEFAULT_OUTPUT), '{"stale": true}\n');
  const {code, errors} = captureErrors(() =>
    checkSnapshot({root: tmp, expected: '{"current": true}\n'}),
  );
  assert.equal(code, 1);
  assert.ok(errors.includes(REGENERATE_COMMAND), errors.join('\n'));
});

test('a missing snapshot fails with the exact regeneration command', (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'openapi-missing-'));
  t.after(() => fs.rmSync(tmp, {recursive: true, force: true}));
  const {code, errors} = captureErrors(() => checkSnapshot({root: tmp, expected: '{}\n'}));
  assert.equal(code, 1);
  assert.ok(errors.includes(REGENERATE_COMMAND), errors.join('\n'));
});

test('a current snapshot passes', (t) => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'openapi-current-'));
  t.after(() => fs.rmSync(tmp, {recursive: true, force: true}));
  fs.mkdirSync(path.dirname(path.join(tmp, DEFAULT_OUTPUT)), {recursive: true});
  fs.writeFileSync(path.join(tmp, DEFAULT_OUTPUT), '{"current": true}\n');
  const {code} = captureErrors(() => checkSnapshot({root: tmp, expected: '{"current": true}\n', quiet: true}));
  assert.equal(code, 0);
});

test('the committed snapshot matches the contracts on disk', contractsReady ? {} : {skip: 'native contracts not generated'}, () => {
  const committed = fs.readFileSync(path.join(root, DEFAULT_OUTPUT), 'utf8');
  assert.equal(committed, renderOpenapiSchema(clientOpenapiSchema()));
});
