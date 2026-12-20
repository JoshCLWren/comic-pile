import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {pathToFileURL} from 'node:url';

import {stageTypesRepo} from './api_artifacts_test_support.mjs';
import {CONTRACTS, REGENERATE_COMMAND, SNAPSHOT, STAMP} from './generate_api_artifacts.mjs';

// #6751: one committed snapshot, a Node-only type step, and a current-commit
// drift guard that prints the regenerate command. The CI job generates from
// Rust once, then compares candidates (including a tampered copy) with Node.

const legacy = 'native/contracts/python-legacy.openapi.json';

/** The examples the fake cargo ran, in order. */
function cargoInvocations(staged) {
  const log = staged('fake-bin/cargo-invocations.log');
  if (!fs.existsSync(log)) return [];
  return fs.readFileSync(log, 'utf8').trim().split('\n').filter(Boolean);
}

/** Stage a repo with a fake `cargo` whose v2 contract has one operation. */
function stageContractRepo(t, {operationId = 'get_widget'} = {}) {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'comic-pile-contract-test-'));
  t.after(() => fs.rmSync(tmp, {recursive: true, force: true}));
  const staged = stageTypesRepo(tmp);
  fs.mkdirSync(path.dirname(staged(legacy)), {recursive: true});
  fs.writeFileSync(staged(legacy), '{"openapi": "3.1.0", "info": {"title": "legacy", "version": "1"}, "paths": {}, "components": {"schemas": {}}}\n');
  const bin = staged('fake-bin');
  fs.mkdirSync(bin);
  const v2 = JSON.stringify({
    paths: {'/api/v2/widget': {get: {operationId, responses: {'204': {description: 'ok'}}}}},
    components: {schemas: {}},
  });
  // Parse `--example <name>` instead of relying on a positional argument, so
  // extra flags before the example name do not silently break the fake cargo.
  // Every invocation is logged so tests can prove generation ran exactly once.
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
    `[ "$example" = "${CONTRACTS[0].example}" ] && { printf '%s\\n' '${v2}'; exit 0; }`,
    `[ "$example" = "${CONTRACTS[1].example}" ] && { printf '%s\\n' '{"paths": {}, "components": {"schemas": {}}}'; exit 0; }`,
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

test('--contract writes the marked snapshot and the Node-only outputs', (t) => {
  const {staged, run} = stageContractRepo(t);
  const result = run('--contract');
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(cargoInvocations(staged), CONTRACTS.map(({example}) => example));
  const snapshot = JSON.parse(fs.readFileSync(staged(SNAPSHOT), 'utf8'));
  assert.equal(snapshot.paths['/api/v2/widget'].get['x-comicpile-native-v2'], true);
  assert.match(fs.readFileSync(staged('frontend/src/generated/nativeV2Client.ts'), 'utf8'), /getWidget\(/);
});

test('--check-contract passes when current and fails on an intentionally stale snapshot', (t) => {
  const {staged, run} = stageContractRepo(t);
  assert.equal(run('--contract').status, 0);
  for (const {output} of CONTRACTS) fs.rmSync(staged(output), {force: true});

  const current = run('--check-contract');
  assert.equal(current.status, 0, current.stderr);
  // The guard regenerates into a temporary directory, never the checkout.
  for (const {output} of CONTRACTS) assert.equal(fs.existsSync(staged(output)), false, output);

  const committed = fs.readFileSync(staged(SNAPSHOT), 'utf8');
  fs.writeFileSync(staged(SNAPSHOT), committed.replace('get_widget', 'get_stale_widget'));
  const stale = run('--check-contract');
  assert.equal(stale.status, 1);
  assert.ok(stale.stderr.split('\n').includes(REGENERATE_COMMAND), stale.stderr);
  assert.equal(REGENERATE_COMMAND, 'pnpm run generate:api-contract');
  assert.match(fs.readFileSync(staged(SNAPSHOT), 'utf8'), /get_stale_widget/, 'the guard must not rewrite the snapshot');
});

test('--contracts writes only the Rust contracts', (t) => {
  const {staged, run} = stageContractRepo(t);
  const before = fs.readFileSync(staged(SNAPSHOT), 'utf8');
  const result = run('--contracts');
  assert.equal(result.status, 0, result.stderr);
  for (const {output} of CONTRACTS) assert.ok(fs.statSync(staged(output)).size > 0, output);
  assert.deepEqual(cargoInvocations(staged), CONTRACTS.map(({example}) => example));
  assert.equal(fs.readFileSync(staged(SNAPSHOT), 'utf8'), before);
  assert.equal(fs.existsSync(staged('frontend/src/generated/openapi.ts')), false);
});

test('--check-contract fails when cargo cannot regenerate the contract', (t) => {
  const {staged, run} = stageContractRepo(t);
  assert.equal(run('--contract').status, 0);
  fs.writeFileSync(staged('fake-bin/cargo'), '#!/bin/sh\nexit 101\n');
  const result = run('--check-contract');
  assert.equal(result.status, 1);
  assert.match(result.stderr, /cargo example v2_openapi failed/);
});

test('--generate-candidate generates once and writes the contracts and candidate', (t) => {
  const {tmp, staged, run} = stageContractRepo(t);
  const candidate = path.join(tmp, 'candidate.json');
  const result = run('--generate-candidate', candidate);
  assert.equal(result.status, 0, result.stderr);
  assert.deepEqual(cargoInvocations(staged), CONTRACTS.map(({example}) => example));
  for (const {output} of CONTRACTS) assert.ok(fs.statSync(staged(output)).size > 0, output);
  assert.ok(fs.statSync(candidate).size > 0);
});

test('--compare-candidate passes on the generated candidate without a second generation', (t) => {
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

test('the fake cargo parses --example regardless of leading flags', (t) => {
  const {staged} = stageContractRepo(t);
  const result = spawnSync(path.join(staged('fake-bin'), 'cargo'), [
    'run', '--locked', '--quiet', '--verbose', '-p', 'comicpile-roll-service', '--example', CONTRACTS[0].example,
  ], {encoding: 'utf8'});
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /get_widget/);
});

test('the stamp fingerprint changes when the generator binary changes', async (t) => {
  const {staged} = stageContractRepo(t);
  const {typesFingerprint} = await import(pathToFileURL(staged('scripts/generate_api_artifacts.mjs')));
  const before = typesFingerprint(staged('.'));
  fs.appendFileSync(staged('tools/openapi-types/node_modules/.bin/openapi-typescript'), '\n');
  assert.notEqual(typesFingerprint(staged('.')), before);
});

test('--types and --ensure need only Node, and --ensure skips when inputs are unchanged', (t) => {
  const {staged, run} = stageContractRepo(t);
  fs.rmSync(staged('fake-bin'), {recursive: true});
  const types = run('--types');
  assert.equal(types.status, 0, types.stderr);
  const stamp = fs.readFileSync(staged(STAMP), 'utf8');

  const clientPath = staged('frontend/src/generated/nativeV2Client.ts');
  fs.writeFileSync(clientPath, '// marker that a regeneration would overwrite\n');
  const skipped = run('--ensure');
  assert.equal(skipped.status, 0, skipped.stderr);
  assert.match(skipped.stdout, /API types are current/);
  assert.equal(fs.readFileSync(clientPath, 'utf8'), '// marker that a regeneration would overwrite\n');

  fs.writeFileSync(staged(SNAPSHOT), fs.readFileSync(staged(SNAPSHOT), 'utf8').replace('get_widget', 'get_gadget'));
  const regenerated = run('--ensure');
  assert.equal(regenerated.status, 0, regenerated.stderr);
  assert.match(fs.readFileSync(clientPath, 'utf8'), /getGadget\(/);
  assert.notEqual(fs.readFileSync(staged(STAMP), 'utf8'), stamp);
});

test('--types fails with a clear message when the snapshot is missing', (t) => {
  const {staged, run} = stageContractRepo(t);
  fs.rmSync(staged(SNAPSHOT));
  const result = run('--types');
  assert.equal(result.status, 1);
  assert.match(result.stderr, /Missing API snapshot/);
});
