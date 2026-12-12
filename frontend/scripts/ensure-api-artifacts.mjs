#!/usr/bin/env node
/**
 * pnpm pre-hook: make sure the generated API files exist before the frontend
 * builds, typechecks or tests.
 *
 * This hook is Node-only. The canonical OpenAPI snapshot is committed, so a
 * clean checkout never needs Cargo, a running backend, a database or a
 * downloaded CI artifact. Generation is skipped when the snapshot, generator
 * scripts and lockfile are unchanged since the last successful run.
 */
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const GENERATED = path.join(ROOT, 'frontend/src/generated');
const SNAPSHOT = path.join(GENERATED, 'openapi.json');
const STAMP = path.join(GENERATED, '.api-types.stamp');
const GENERATOR = path.join(ROOT, 'frontend/scripts/generate-api-types.mjs');
const OUTPUTS = [
  path.join(GENERATED, 'openapi.ts'),
  path.join(GENERATED, 'nativeV2Client.ts'),
];
const INPUTS = [
  SNAPSHOT,
  GENERATOR,
  path.join(ROOT, 'frontend/scripts/generate-native-client.mjs'),
  path.join(ROOT, 'frontend/scripts/openapi-json.mjs'),
  path.join(ROOT, 'frontend/package.json'),
  path.join(ROOT, 'package.json'),
  path.join(ROOT, 'pnpm-lock.yaml'),
];

/**
 * Hash every input that changes generated API output.
 *
 * @returns {string} Hex digest.
 */
export function inputHash() {
  const hash = crypto.createHash('sha256');
  for (const file of INPUTS) {
    hash.update(path.relative(ROOT, file));
    hash.update('\0');
    if (fs.existsSync(file)) hash.update(fs.readFileSync(file));
    hash.update('\0');
  }
  return hash.digest('hex');
}

/**
 * Whether every output exists and was produced from the current inputs.
 *
 * @returns {boolean} True when generation can be skipped.
 */
export function artifactsCurrent() {
  if (!OUTPUTS.every((file) => fs.existsSync(file)) || !fs.existsSync(STAMP)) return false;
  return fs.readFileSync(STAMP, 'utf8').trim() === inputHash();
}

export function main(argv = process.argv.slice(2)) {
  if (!fs.existsSync(SNAPSHOT)) {
    console.error(`Committed OpenAPI snapshot is missing:\n  ${path.relative(ROOT, SNAPSHOT)}`);
    console.error('pnpm run generate:api-contract');
    return 1;
  }
  const check = argv.includes('--check');
  if (!check && artifactsCurrent()) {
    console.log('Using cached generated API files (inputs unchanged).');
    return 0;
  }
  const args = [GENERATOR];
  if (check) args.push('--check');
  const result = spawnSync(process.execPath, args, {cwd: ROOT, stdio: 'inherit'});
  if (result.status !== 0) return result.status ?? 1;
  if (!check) {
    fs.mkdirSync(GENERATED, {recursive: true});
    fs.writeFileSync(STAMP, `${inputHash()}\n`, 'utf8');
  }
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exit(main());
}
