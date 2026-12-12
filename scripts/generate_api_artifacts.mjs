#!/usr/bin/env node
/**
 * Compatibility entry point for API artifact generation.
 *
 * Prefer the explicit package scripts:
 *   pnpm run generate:api-contract  # Rust contracts + committed snapshot + types
 *   pnpm run generate:api-types     # Node-only types/client from the snapshot
 *
 * Modes:
 *   (default)     Rust contracts, snapshot, types and client.
 *   --contracts   Rust contracts only.
 *   --frontend    Node-only types/client from the committed snapshot.
 *   --ensure      Regenerate contracts when Cargo exists, then types.
 */
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {hasCargo, generateContracts} from './generate_api_contract.mjs';
import {main as exportSchema} from './export_openapi_schema.mjs';
import {main as generateTypes} from '../frontend/scripts/generate-api-types.mjs';

export function main(argv = process.argv.slice(2)) {
  const mode = argv[0] ?? '--all';
  if (argv.length > 1 || !['--all', '--contracts', '--frontend', '--ensure'].includes(mode)) {
    console.error('usage: generate_api_artifacts.mjs [--contracts | --frontend | --ensure]');
    return 2;
  }
  if (mode === '--all' || mode === '--contracts') generateContracts();
  if (mode === '--ensure' && hasCargo()) generateContracts();
  if (mode === '--all') {
    const code = exportSchema([]);
    if (code !== 0) return code;
  }
  if (mode !== '--contracts') return generateTypes([]);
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
