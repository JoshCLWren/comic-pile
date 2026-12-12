#!/usr/bin/env node
/**
 * Generate frontend API types and the native request client from the single
 * committed OpenAPI snapshot.
 *
 * This is a Node-only step: it never runs Cargo and never reads the Rust
 * contracts. The pinned openapi-typescript dependency comes from the pnpm
 * lockfile instead of `pnpm dlx`.
 *
 *   pnpm run generate:api-types
 *   pnpm run generate:api-types -- --check
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {parseJsonPreservingFloats} from './openapi-json.mjs';
import {CLIENT_OUTPUT, UNIFIED_SCHEMA, renderNativeClient} from './generate-native-client.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
export const SNAPSHOT = UNIFIED_SCHEMA;
export const TYPES_OUTPUT = 'frontend/src/generated/openapi.ts';
export const NATIVE_CLIENT_OUTPUT = CLIENT_OUTPUT;
const GENERATOR_BIN = 'openapi-typescript';

/**
 * Render TypeScript types with the pinned openapi-typescript binary.
 *
 * @param {string} schema - Absolute snapshot path.
 * @param {string} output - Absolute output path.
 */
export function generateTypes(schema, output) {
  fs.mkdirSync(path.dirname(output), {recursive: true});
  const result = spawnSync('pnpm', ['exec', GENERATOR_BIN, schema, '--output', output], {
    cwd: ROOT,
    stdio: 'inherit',
  });
  if (result.status !== 0) throw new Error(`${GENERATOR_BIN} failed (exit ${result.status})`);
}

const sameBytes = (a, b) => fs.existsSync(a) && fs.readFileSync(a).equals(fs.readFileSync(b));

export function main(argv = process.argv.slice(2)) {
  let schema = SNAPSHOT;
  let output = TYPES_OUTPUT;
  let clientOutput = NATIVE_CLIENT_OUTPUT;
  let check = false;
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--check') check = true;
    else if (argv[i] === '--schema') schema = argv[++i];
    else if (argv[i] === '--output') output = argv[++i];
    else if (argv[i] === '--client-output') clientOutput = argv[++i];
    else {
      console.error(`unknown argument: ${argv[i]}`);
      return 2;
    }
  }
  const schemaAbs = path.resolve(ROOT, schema);
  const outputAbs = path.resolve(ROOT, output);
  const clientAbs = path.resolve(ROOT, clientOutput);
  if (!fs.existsSync(schemaAbs)) {
    console.error(`Committed OpenAPI snapshot is missing: ${schema}`);
    console.error('pnpm run generate:api-contract');
    return 1;
  }
  const snapshot = parseJsonPreservingFloats(fs.readFileSync(schemaAbs, 'utf8'));
  const renderedClient = renderNativeClient(snapshot);

  if (!check) {
    generateTypes(schemaAbs, outputAbs);
    console.log(`Generated TypeScript API types: ${output}`);
    fs.mkdirSync(path.dirname(clientAbs), {recursive: true});
    fs.writeFileSync(clientAbs, renderedClient, 'utf8');
    console.log(`Generated native v2 request client: ${clientOutput}`);
    return 0;
  }

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'comic-pile-openapi-'));
  try {
    const generated = path.join(tmp, path.basename(output));
    generateTypes(schemaAbs, generated);
    const typesCurrent = sameBytes(outputAbs, generated);
    const clientCurrent = fs.existsSync(clientAbs) && fs.readFileSync(clientAbs, 'utf8') === renderedClient;
    if (typesCurrent && clientCurrent) {
      console.log(`Verified generated TypeScript API types: ${output}`);
      console.log(`Verified generated native v2 client: ${clientOutput}`);
      return 0;
    }
  } finally {
    fs.rmSync(tmp, {recursive: true, force: true});
  }
  console.log(
    `Generated TypeScript API artifacts are stale:\n  ${output}\n  ${clientOutput}\n` +
      'Run `pnpm run generate:api-types` (generated files are build outputs).',
  );
  return 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exit(main());
}
