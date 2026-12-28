#!/usr/bin/env node
/**
 * Build the API contract snapshot and the frontend API files (#6751).
 *
 * Exactly one generated API file is committed: the canonical OpenAPI snapshot
 * frontend/src/generated/openapi.json. It is the owner's narrow exception to
 * the 2026-11-29 rule that parallel PRs never share generated files, so that a
 * frontend-only checkout never compiles Rust. openapi.ts and nativeV2Client.ts
 * stay untracked build outputs.
 *
 * Modes:
 *   --contract        `pnpm run generate:api-contract` (needs cargo). Runs the
 *                     `v2_openapi` and `same_path_openapi` examples of
 *                     comicpile-roll-service, merges their contracts into the
 *                     snapshot, then renders the types and client.
 *   --types           `pnpm run generate:api-types` (Node only). Renders
 *                     openapi.ts and nativeV2Client.ts from the snapshot.
 *   --ensure          What the frontend pnpm pre-hooks run (Node only): the
 *                     --types step, skipped when a stamp shows the outputs
 *                     already match the snapshot and generators.
 *   --check-contract  Current-commit drift guard (needs cargo). Regenerates the
 *                     snapshot from Rust into a temporary directory, without
 *                     reading the tracked file, and fails unless the committed
 *                     snapshot matches byte for byte. Kept for deploy/local
 *                     callers that have no separate generation step.
 *   --contracts       Writes only the two gitignored Rust contracts under
 *                     native/contracts/ (needs cargo), for the route checks
 *                     that read them.
 *   --generate-candidate <path>
 *                     One generation for a whole CI job (needs cargo): runs the
 *                     two Rust examples once, writes the gitignored contracts
 *                     under native/contracts/, and renders the snapshot
 *                     candidate to <path>.
 *   --compare-candidate <path>
 *                     Node-only drift guard for a job that already generated:
 *                     fails unless the committed snapshot matches the
 *                     candidate byte for byte. Never writes the committed file.
 * No mode means --contract.
 */
import {spawnSync} from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {clientOpenapiSchema, renderOpenapiSchema} from './export_openapi_schema.mjs';
import {CLIENT_OUTPUT} from './generate_native_client.mjs';
import {GENERATOR_BIN, GENERATOR_PACKAGE, SCHEMA_INPUT, TYPES_OUTPUT, main as generateTypes} from './generate_openapi_types.mjs';

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const SNAPSHOT = SCHEMA_INPUT;
export const REGENERATE_COMMAND = 'pnpm run generate:api-contract';
export const CONTRACTS = [
  {example: 'v2_openapi', output: 'native/contracts/v2-runtime.openapi.json'},
  {example: 'same_path_openapi', output: 'native/contracts/same-path-runtime.openapi.json'},
];
export const FRONTEND_OUTPUTS = [TYPES_OUTPUT, CLIENT_OUTPUT];
export const STAMP = 'frontend/src/generated/.api-types.stamp';
const STAMP_INPUTS = [
  SNAPSHOT,
  'scripts/generate_openapi_types.mjs',
  'scripts/generate_native_client.mjs',
  'scripts/export_openapi_schema.mjs',
];

/** Run the two Rust contract examples, writing each contract under `dir`. */
export function generateContracts(root = ROOT, dir = root) {
  const written = {};
  for (const {example, output} of CONTRACTS) {
    const result = spawnSync(
      'cargo',
      ['run', '--locked', '--quiet', '-p', 'comicpile-roll-service', '--example', example],
      {cwd: root, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit']},
    );
    if (result.status !== 0 || !result.stdout) {
      throw new Error(`cargo example ${example} failed (exit ${result.status}); ${output} not written`);
    }
    const target = path.join(dir, output);
    fs.mkdirSync(path.dirname(target), {recursive: true});
    fs.writeFileSync(target, result.stdout, 'utf8');
    written[example] = target;
  }
  return {nativeRuntime: written.v2_openapi, samePath: written.same_path_openapi};
}

/** The snapshot text for contracts already written to disk. */
export function renderSnapshot(contracts) {
  return renderOpenapiSchema(clientOpenapiSchema(contracts));
}

/** The snapshot text the Rust router describes right now. */
export function renderSnapshotFromRust(root = ROOT, dir = root) {
  return renderSnapshot(generateContracts(root, dir));
}

/**
 * Run the Rust examples once, keep their contracts for the route checks, and
 * write the rendered snapshot to `candidate` for later comparisons.
 */
export function writeSnapshotCandidate(candidate, root = ROOT) {
  const target = path.resolve(candidate);
  const rendered = renderSnapshot(generateContracts(root));
  fs.mkdirSync(path.dirname(target), {recursive: true});
  fs.writeFileSync(target, rendered, 'utf8');
  return target;
}

/** Compare a previously generated candidate with the committed snapshot (Node only). */
export function checkCandidate(candidate, root = ROOT) {
  const target = path.resolve(candidate);
  if (!fs.existsSync(target)) {
    console.error(`Missing generated API snapshot candidate ${candidate}.`);
    console.error('Generate it from Rust before comparing (one generation per job).');
    return 1;
  }
  return checkSnapshot(fs.readFileSync(target, 'utf8'), root);
}

/** Compare a freshly rendered snapshot with the committed one. */
export function checkSnapshot(rendered, root = ROOT) {
  const target = path.join(root, SNAPSHOT);
  const committed = fs.existsSync(target) ? fs.readFileSync(target, 'utf8') : null;
  if (committed === rendered) {
    console.log(`Verified committed API snapshot: ${SNAPSHOT}`);
    return 0;
  }
  console.error(`The committed API snapshot ${SNAPSHOT} does not match the Rust router.`);
  console.error('Regenerate it from the merged Rust source (never hand-merge the JSON):');
  console.error(REGENERATE_COMMAND);
  return 1;
}

const sha256 = (data) => crypto.createHash('sha256').update(data).digest('hex');

/** Fingerprint of everything the Node-only type step reads, including the generator binary itself. */
export function typesFingerprint(root = ROOT) {
  // A manually replaced generator binary must not keep a stale stamp valid:
  // hash the binary (the lockfile-pinned .bin shim follows at generation time).
  const binPath = path.join(root, GENERATOR_BIN);
  const binaryHash = fs.existsSync(binPath) ? sha256(fs.readFileSync(binPath)) : 'missing';
  const parts = STAMP_INPUTS.map((rel) => `${rel}:${sha256(fs.readFileSync(path.join(root, rel)))}`);
  return `${GENERATOR_PACKAGE}\n${GENERATOR_BIN}:${binaryHash}\n${parts.join('\n')}\n`;
}

export function typesAreCurrent(root = ROOT) {
  const stamp = path.join(root, STAMP);
  if (!fs.existsSync(stamp)) return false;
  if (!FRONTEND_OUTPUTS.every((rel) => fs.existsSync(path.join(root, rel)))) return false;
  return fs.readFileSync(stamp, 'utf8') === typesFingerprint(root);
}

function writeTypes(root) {
  const code = generateTypes([], {root});
  if (code === 0) fs.writeFileSync(path.join(root, STAMP), typesFingerprint(root), 'utf8');
  return code;
}

export function main(argv = process.argv.slice(2), {root = ROOT} = {}) {
  const mode = argv[0] ?? '--contract';
  const modes = [
    '--contract',
    '--types',
    '--ensure',
    '--check-contract',
    '--contracts',
    '--generate-candidate',
    '--compare-candidate',
  ];
  const takesCandidate = mode === '--generate-candidate' || mode === '--compare-candidate';
  const expectedArgs = takesCandidate ? 2 : 1;
  // No arguments at all keeps defaulting to --contract.
  const hasValidArgs = argv.length === expectedArgs || (argv.length === 0 && mode === '--contract');
  if (!modes.includes(mode) || !hasValidArgs) {
    console.error(`usage: generate_api_artifacts.mjs [${modes.join(' | ')}]`);
    console.error('       generate_api_artifacts.mjs (--generate-candidate | --compare-candidate) <path>');
    return 2;
  }
  if (mode === '--generate-candidate') {
    const target = writeSnapshotCandidate(argv[1], root);
    console.log(`Wrote API snapshot candidate from the Rust router: ${target}`);
    console.log(`Wrote Rust contracts: ${CONTRACTS.map(({output}) => output).join(', ')}`);
    return 0;
  }
  if (mode === '--compare-candidate') {
    return checkCandidate(argv[1], root);
  }
  if (mode === '--check-contract') {
    const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'comic-pile-contract-'));
    try {
      return checkSnapshot(renderSnapshotFromRust(root, tmp), root);
    } finally {
      fs.rmSync(tmp, {recursive: true, force: true});
    }
  }
  if (mode === '--contracts') {
    generateContracts(root);
    console.log(`Wrote Rust contracts: ${CONTRACTS.map(({output}) => output).join(', ')}`);
    return 0;
  }
  if (mode === '--contract') {
    const target = path.join(root, SNAPSHOT);
    fs.mkdirSync(path.dirname(target), {recursive: true});
    fs.writeFileSync(target, renderSnapshotFromRust(root), 'utf8');
    console.log(`Wrote API snapshot from the Rust router: ${SNAPSHOT}`);
  }
  if (mode === '--ensure' && typesAreCurrent(root)) {
    console.log('API types are current with the committed snapshot.');
    return 0;
  }
  return writeTypes(root);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exit(main());
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
