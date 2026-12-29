import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {pathToFileURL} from 'node:url';

import {stageTypesRepo} from './api_artifacts_test_support.mjs';
import {CONTRACTS, FRONTEND_OUTPUTS, REGENERATE_COMMAND, ROOT, SNAPSHOT, STAMP} from './generate_api_artifacts.mjs';

// #6751/#6766: one committed snapshot from the canonical Rust exporter, a
// Node-only type step, and a current-commit drift guard that prints the exact
// regenerate command. No native client, no legacy merge.

function cargoInvocations(staged) {
  const log = staged('fake-bin/cargo-invocations.log');
  if (!fs.existsSync(log)) return [];
  return fs.readFileSync(log, 'utf8').trim().split('\n').filter(Boolean);
}

function stageContractRepo(t, {operationId = 'get_widget'} = {}) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'comic-pile-contract-test-'));
  t.after(() => fs.rmSync(tmp, {recursive: true, force: true}));
  const staged = stageTypesRepo(tmp);
  const bin = staged('fake-bin');
  fs.mkdirSync(bin);
  const canonical = JSON.stringify({
    openapi: '3.1.0',
    info: {title: 'canonical', version: '1'},
    paths: {'/api/v2/widget': {get: {operationId, responses: {'204': {description: 'ok'}}}}},
    components: {schemas: {}},
  });
  fs.writeFileSync(path.join(bin, 'cargo'), [
    '#!/bin/sh',
    'set -eu',
    'example=',
    'prev=',
    'for arg in "$@"; do',
    '  if [ "$prev" = "--example" ]; then example="$arg"; break; fi',
    '  prev="$arg"',
    'done',
    `printf '%s\\n' "$example" >> '${path.join(bin, 'cargo-invocations.log')}'`,
    `[ "$example" = "${CONTRACTS[0].example}" ] && { printf '%s\\n' '${canonical}'; exit 0; }`,
    'exit 3',
    '',
  ].join('\n'));
  fs.chmodSync(path.join(bin, 'cargo'), 0o755);
  const run = (...args) => spawnSync(process.execPath, [staged('scripts/generate_api_artifacts.mjs'), ...args], {
    cwd: tmp,
    env: {...process.env, PATH: bin},
    encoding: 'utf8',
  });
  return {tmp, staged, run};
}

test('--contract writes the snapshot and Node-only types (no native client)', (t) => {
  const {staged, run} = stageContractRepo(t);
  const result = run('--contract');
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(cargoInvocations(staged), CONTRACTS.map(({example}) => example));
  const snapshot = JSON.parse(fs.readFileSync(staged(SNAPSHOT), 'utf8'));
  assert.equal(snapshot.paths['/api/v2/widget'].get.operationId, 'get_widget');
  assert.equal(fs.existsSync(staged('frontend/src/generated/nativeV2Client.ts')), false);
  assert.ok(fs.existsSync(staged('frontend/src/generated/openapi.ts')));
});

test('--check-contract passes when current and fails on an intentionally stale snapshot', (t) => {
  const {staged, run} = stageContractRepo(t);
  assert.equal(run('--contract').status, 0);
  for (const {output} of CONTRACTS) fs.rmSync(staged(output), {force: true});

  const current = run('--check-contract');
  assert.equal(current.status, 0, current.stderr);
  for (const {output} of CONTRACTS) assert.equal(fs.existsSync(staged(output)), false, output);

  const committed = fs.readFileSync(staged(SNAPSHOT), 'utf8');
  fs.writeFileSync(staged(SNAPSHOT), committed.replace('get_widget', 'get_stale_widget'));
  const stale = run('--check-contract');
  assert.equal(stale.status, 1);
  assert.ok(stale.stderr.split('\n').includes(REGENERATE_COMMAND), stale.stderr);
  assert.equal(REGENERATE_COMMAND, 'pnpm run generate:api-contract');
  assert.match(fs.readFileSync(staged(SNAPSHOT), 'utf8'), /get_stale_widget/, 'the guard must not rewrite the snapshot');
});

test('--check-contract fails when cargo cannot regenerate', (t) => {
  const {staged, run} = stageContractRepo(t);
  assert.equal(run('--contract').status, 0);
  const committed = fs.readFileSync(staged(SNAPSHOT), 'utf8');
  fs.rmSync(staged('fake-bin/cargo'), {force: true});
  const result = run('--check-contract');
  assert.equal(result.status, 1);
  assert.match(result.stderr, /cargo example v2_openapi failed/);
  assert.equal(fs.readFileSync(staged(SNAPSHOT), 'utf8'), committed);
});

test('--contracts writes only the Rust contract', (t) => {
  const {staged, run} = stageContractRepo(t);
  const before = fs.readFileSync(staged(SNAPSHOT), 'utf8');
  const result = run('--contracts');
  assert.equal(result.status, 0, result.stderr);
  for (const {output} of CONTRACTS) assert.ok(fs.statSync(staged(output)).size > 0, output);
  assert.deepEqual(cargoInvocations(staged), CONTRACTS.map(({example}) => example));
  assert.equal(fs.readFileSync(staged(SNAPSHOT), 'utf8'), before);
  assert.equal(fs.existsSync(staged('frontend/src/generated/openapi.ts')), false);
});

test('--generate-candidate generates once and --compare-candidate compares without cargo', (t) => {
  const {tmp, staged, run} = stageContractRepo(t);
  assert.equal(run('--contract').status, 0);
  fs.rmSync(staged('fake-bin/cargo-invocations.log'), {force: true});
  const candidate = path.join(tmp, 'candidate.json');
  assert.equal(run('--generate-candidate', candidate).status, 0);
  const generated = cargoInvocations(staged);
  assert.deepEqual(generated, CONTRACTS.map(({example}) => example));

  const compared = run('--compare-candidate', candidate);
  assert.equal(compared.status, 0, compared.stderr);
  assert.match(compared.stdout, /Verified committed API snapshot/);
  assert.deepEqual(cargoInvocations(staged), generated, 'the compare phase must not run cargo');
});

test('--compare-candidate rejects a tampered copy and never mutates the committed snapshot', (t) => {
  const {tmp, staged, run} = stageContractRepo(t);
  assert.equal(run('--contract').status, 0);
  fs.rmSync(staged('fake-bin/cargo-invocations.log'), {force: true});
  const candidate = path.join(tmp, 'candidate.json');
  fs.copyFileSync(staged(SNAPSHOT), candidate);
  const tampered = path.join(tmp, 'tampered.json');
  fs.copyFileSync(candidate, tampered);
  fs.appendFileSync(tampered, '\n');
  const committed = fs.readFileSync(staged(SNAPSHOT), 'utf8');

  const result = run('--compare-candidate', tampered);
  assert.equal(result.status, 1);
  assert.ok(result.stderr.split('\n').includes(REGENERATE_COMMAND), result.stderr);
  assert.equal(fs.readFileSync(staged(SNAPSHOT), 'utf8'), committed);
  assert.deepEqual(cargoInvocations(staged), [], 'the compare phase must not run cargo');
});

test('--compare-candidate fails when nothing was generated', (t) => {
  const {tmp, run} = stageContractRepo(t);
  const result = run('--compare-candidate', path.join(tmp, 'missing.json'));
  assert.equal(result.status, 1);
  assert.match(result.stderr, /Missing generated API snapshot candidate/);
});

test('--ensure skips when inputs are unchanged and regenerates when snapshot changes', (t) => {
  const {staged, run} = stageContractRepo(t);
  fs.rmSync(staged('fake-bin'), {recursive: true});
  const types = run('--types');
  assert.equal(types.status, 0, types.stderr);
  const stamp = fs.readFileSync(staged(STAMP), 'utf8');
  const typePath = staged('frontend/src/generated/openapi.ts');
  fs.writeFileSync(typePath, '// marker that a regeneration would overwrite\n');

  const skipped = run('--ensure');
  assert.equal(skipped.status, 0, skipped.stderr);
  assert.match(skipped.stdout, /API types are current/);
  assert.equal(fs.readFileSync(typePath, 'utf8'), '// marker that a regeneration would overwrite\n');

  fs.writeFileSync(staged(SNAPSHOT), fs.readFileSync(staged(SNAPSHOT), 'utf8').replace('get_widget', 'get_gadget'));
  const regenerated = run('--ensure');
  assert.equal(regenerated.status, 0, regenerated.stderr);
  assert.notEqual(fs.readFileSync(staged(STAMP), 'utf8'), stamp);
});

test('--types fails with a clear message when the snapshot is missing', (t) => {
  const {staged, run} = stageContractRepo(t);
  fs.rmSync(staged(SNAPSHOT));
  const result = run('--types');
  assert.equal(result.status, 1);
  assert.match(result.stderr, /Missing API snapshot/);
});

// Pull request checks do not run the production deploy, so a file that the
// generator no longer writes must not stay in the deploy's required list.
test('the production deploy requires only files that the generator provides', () => {
  const workflow = fs.readFileSync(path.join(ROOT, '.github/workflows/deploy-production.yml'), 'utf8');
  const required = workflow.match(/frontend\/src\/generated\/[\w.-]+\.(?:json|ts)\b/g) ?? [];
  assert.notEqual(required.length, 0);
  const provided = new Set([SNAPSHOT, ...FRONTEND_OUTPUTS]);
  assert.deepEqual(required.filter((file) => !provided.has(file)), []);
});
