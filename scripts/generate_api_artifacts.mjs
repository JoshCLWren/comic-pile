#!/usr/bin/env node
/**
 * Build every generated API artifact. None of them is committed.
 *
 * Owner rule (2026-11-29): parallel PRs must not share generated files. The
 * Rust runtime contracts and the frontend schema, types and native client were
 * committed outputs that nearly every route/DTO PR rewrote, so they conflicted
 * constantly. They are build outputs now (gitignored) and this script is the one
 * place that produces them.
 *
 * Pipeline:
 *   1. Rust stage (needs cargo): the `v2_openapi` and `same_path_openapi`
 *      examples of comicpile-roll-service write
 *      native/contracts/{v2-runtime,same-path-runtime}.openapi.json.
 *   2. Node stage: scripts/generate_openapi_types.mjs merges those contracts
 *      into frontend/src/generated/{openapi.json,openapi.ts,nativeV2Client.ts}.
 *
 * Modes:
 *   (default)     both stages. Fails loudly if either generator fails.
 *   --contracts   Rust stage only.
 *   --frontend    Node stage only (uses the contracts already on disk).
 *   --ensure      what the pnpm pre-hooks run: Rust stage when cargo exists
 *                 (incremental, so edits to Rust DTOs are always picked up),
 *                 otherwise reuse contracts a CI job produced; then Node stage.
 *                 Fails when neither cargo nor contracts are available.
 */
import {spawnSync} from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {main as generateTypes} from './generate_openapi_types.mjs';

export const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const CONTRACTS = [
  {example: 'v2_openapi', output: 'native/contracts/v2-runtime.openapi.json'},
  {example: 'same_path_openapi', output: 'native/contracts/same-path-runtime.openapi.json'},
];
export const FRONTEND_OUTPUTS = [
  'frontend/src/generated/openapi.json',
  'frontend/src/generated/openapi.ts',
  'frontend/src/generated/nativeV2Client.ts',
];

export const hasCargo = () => spawnSync('cargo', ['--version'], {stdio: 'ignore'}).status === 0;
export const contractsPresent = (root = ROOT) => CONTRACTS.every(({output}) => fs.existsSync(path.join(root, output)));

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

export function main(argv = process.argv.slice(2)) {
  const mode = argv[0] ?? '--all';
  if (argv.length > 1 || !['--all', '--contracts', '--frontend', '--ensure'].includes(mode)) {
    console.error('usage: generate_api_artifacts.mjs [--contracts | --frontend | --ensure]');
    return 2;
  }
  if (mode === '--all' || mode === '--contracts') generateContracts();
  if (mode === '--ensure') {
    if (hasCargo()) generateContracts();
    else if (!contractsPresent()) {
      console.error(
        'No Rust toolchain and no generated contracts in native/contracts/.\n' +
          'Install Rust (rustup) or download the CI `resolved-ingress-<sha>` artifact, then retry.',
      );
      return 1;
    }
  }
  if (mode !== '--contracts') {
    const code = generateTypes([]);
    if (code !== 0) return code;
  }
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exit(main());
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
