#!/usr/bin/env node
/**
 * Generate the frontend API types and native client from the committed
 * OpenAPI snapshot, with Node only (#6751).
 *
 * Input: frontend/src/generated/openapi.json, the one tracked API snapshot that
 * `pnpm run generate:api-contract` derives from the Rust router. Outputs (never
 * committed): frontend/src/generated/openapi.ts, rendered by the
 * lockfile-pinned openapi-typescript in tools/openapi-types, and
 * frontend/src/generated/nativeV2Client.ts. No cargo, network or running
 * backend is involved. `--check` verifies both outputs without writing.
 */
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {CLIENT_OUTPUT, generateNativeClient, renderNativeClient} from './generate_native_client.mjs';
import {parseJsonPreservingFloats} from './export_openapi_schema.mjs';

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
  const defaultOutputs = schema === SCHEMA_INPUT && output === TYPES_OUTPUT;
  const schemaAbs = path.resolve(root, schema);
  const outputAbs = path.resolve(root, output);
  if (!fs.existsSync(schemaAbs)) {
    console.error(`Missing API snapshot ${schema}; run \`pnpm run generate:api-contract\` (needs cargo).`);
    return 1;
  }

  if (!check) {
    generateTypes(schemaAbs, outputAbs, root);
    console.log(`Generated TypeScript API types with ${GENERATOR_PACKAGE}: ${output}`);
    if (defaultOutputs) {
      generateNativeClient(schemaAbs, path.resolve(root, CLIENT_OUTPUT));
      console.log(`Generated native v2 request client: ${CLIENT_OUTPUT}`);
    }
    return 0;
  }

  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'comic-pile-openapi-'));
  try {
    const generated = path.join(tmp, path.basename(output));
    generateTypes(schemaAbs, generated, root);
    const typesCurrent = sameBytes(outputAbs, generated);
    let clientCurrent = true;
    if (defaultOutputs) {
      const rendered = renderNativeClient(parseJsonPreservingFloats(fs.readFileSync(schemaAbs, 'utf8')));
      const clientAbs = path.resolve(root, CLIENT_OUTPUT);
      clientCurrent = fs.existsSync(clientAbs) && fs.readFileSync(clientAbs, 'utf8') === rendered;
    }
    if (typesCurrent && clientCurrent) {
      console.log(`Verified generated TypeScript API types: ${output}`);
      if (defaultOutputs) console.log(`Verified generated native v2 client: ${CLIENT_OUTPUT}`);
      return 0;
    }
  } finally {
    fs.rmSync(tmp, {recursive: true, force: true});
  }
  console.log(
    `Generated TypeScript API artifacts are stale:\n  ${output}\n  ${defaultOutputs ? CLIENT_OUTPUT : 'native v2 client skipped'}\n` +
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
