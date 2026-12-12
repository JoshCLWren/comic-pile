#!/usr/bin/env node
/**
 * Regenerate the OpenAPI contract and the single committed snapshot.
 *
 * This is the only generator that needs Cargo: it runs the roll-service
 * OpenAPI examples, renders the merged client schema into
 * frontend/src/generated/openapi.json, then derives the untracked TypeScript
 * types and native client from that snapshot.
 *
 * Run from the repository root:
 *   pnpm run generate:api-contract
 */
import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {main as exportSchema} from './export_openapi_schema.mjs';
import {main as generateTypes} from '../frontend/scripts/generate-api-types.mjs';

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const CONTRACTS = [
  {example: 'v2_openapi', output: 'native/contracts/v2-runtime.openapi.json'},
  {example: 'same_path_openapi', output: 'native/contracts/same-path-runtime.openapi.json'},
];

export const hasCargo = () => spawnSync('cargo', ['--version'], {stdio: 'ignore'}).status === 0;
export const contractsPresent = (root = ROOT) =>
  CONTRACTS.every(({output}) => fs.existsSync(path.join(root, output)));

/**
 * Run the Rust OpenAPI examples and write their contracts.
 *
 * @param {string} root - Repository root.
 */
export function generateContracts(root = ROOT) {
  for (const {example, output} of CONTRACTS) {
    const result = spawnSync(
      'cargo',
      ['run', '--locked', '--quiet', '-p', 'comicpile-roll-service', '--example', example],
      {cwd: root, encoding: 'utf8', maxBuffer: 256 * 1024 * 1024, stdio: ['ignore', 'pipe', 'inherit']},
    );
    if (result.status !== 0 || !result.stdout) {
      throw new Error(`cargo example ${example} failed (exit ${result.status}); ${output} not written`);
    }
    const target = path.join(root, output);
    fs.mkdirSync(path.dirname(target), {recursive: true});
    fs.writeFileSync(target, result.stdout, 'utf8');
    console.log(`Generated ${output}`);
  }
}

export function main() {
  if (!hasCargo()) {
    console.error('Cargo is required to regenerate the OpenAPI contract.');
    return 1;
  }
  generateContracts();
  const exported = exportSchema([]);
  if (exported !== 0) return exported;
  return generateTypes([]);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exit(main());
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
