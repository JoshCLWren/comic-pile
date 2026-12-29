#!/usr/bin/env node
/**
 * Generate the frontend API types from the committed OpenAPI snapshot, with
 * Node only (#6751, #6766).
 *
 * Input: frontend/src/generated/openapi.json, the one tracked API snapshot that
 * `pnpm run generate:api-contract` derives from the Rust router. Output (never
 * committed): frontend/src/generated/openapi.ts, rendered by the lockfile-pinned
 * openapi-typescript in tools/openapi-types. No cargo, network or running
 * backend is involved. `--check` verifies the output without writing.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const SCHEMA_INPUT = 'frontend/src/generated/openapi.json';
export const TYPES_OUTPUT = 'frontend/src/generated/openapi.ts';
export const GENERATOR_PACKAGE = 'openapi-typescript@7.10.1';
/** The lockfile-pinned generator binary, installed by `pnpm install`. */
export const GENERATOR_BIN = 'tools/openapi-types/node_modules/.bin/openapi-typescript';

export const generatorCommand = (schema, output, root = ROOT) => [path.join(root, GENERATOR_BIN), schema, '--output', output];

function generateTypes(schema, output, root) {
  const [cmd, ...args] = generatorCommand(schema, output, root);
  if (!fs.existsSync(cmd)) {
    throw new Error(`${GENERATOR_PACKAGE} is not installed at ${GENERATOR_BIN}; run \`pnpm install\` first`);
  }
  fs.mkdirSync(path.dirname(output), {recursive: true});
  const result = spawnSync(cmd, args, {cwd: root, stdio: ['ignore', 'ignore', 'inherit']});
  if (result.status !== 0) throw new Error(`${GENERATOR_PACKAGE} failed (exit ${result.status})`);
}

const sameBytes = (a, b) => fs.existsSync(a) && fs.readFileSync(a).equals(fs.readFileSync(b));

export function main(argv = process.argv.slice(2), {root = ROOT} = {}) {
  let schema = SCHEMA_INPUT;
  let output = TYPES_OUTPUT;
  let check = false;
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--check') check = true;
    else if (argv[i] === '--schema') schema = argv[++i];
    else if (argv[i] === '--output') output = argv[++i];
    else {
      console.error(`unknown argument: ${argv[i]}`);
      return 2;
    }
  }
  const schemaAbs = path.resolve(root, schema);
  const outputAbs = path.resolve(root, output);
  if (!fs.existsSync(schemaAbs)) {
    console.error(`Missing API snapshot ${schema}; run \`pnpm run generate:api-contract\` (needs cargo).`);
    return 1;
  }

  if (!check) {
    generateTypes(schemaAbs, outputAbs, root);
    console.log(`Generated TypeScript API types with ${GENERATOR_PACKAGE}: ${output}`);
    return 0;
  }

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'comic-pile-openapi-'));
  try {
    const generated = path.join(tmp, path.basename(output));
    generateTypes(schemaAbs, generated, root);
    if (sameBytes(outputAbs, generated)) {
      console.log(`Verified generated TypeScript API types: ${output}`);
      return 0;
    }
  } finally {
    fs.rmSync(tmp, {recursive: true, force: true});
  }
  console.log(
    `Generated TypeScript API types are stale: ${output}\n` +
      'Run `pnpm run generate:api-types`.',
  );
  return 1;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exit(main());
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
