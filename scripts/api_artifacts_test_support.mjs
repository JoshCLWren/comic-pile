/**
 * Shared fixture for the API artifact script tests (#6751): a throwaway repo
 * holding the Node-only generator scripts, a tiny committed-style snapshot and
 * a fake pinned openapi-typescript binary, so tests need no cargo, network or
 * real generated files.
 */
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {GENERATOR_BIN, SCHEMA_INPUT} from './generate_openapi_types.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

export const STAGED_SCRIPTS = [
  'scripts/generate_openapi_types.mjs',
  'scripts/generate_api_artifacts.mjs',
];

/** A minimal snapshot with one operation. */
export function tinySnapshot(operationId = 'get_widget') {
  const schema = {
    openapi: '3.1.0',
    info: {title: 'fixture', version: '1'},
    paths: {
      '/api/v2/widget': {
        get: {operationId, responses: {'204': {description: 'ok'}}},
      },
    },
    components: {schemas: {}},
  };
  return `${JSON.stringify(schema, null, 2)}\n`;
}

/** Stage the fixture repo under `tmp`; returns a resolver for paths in it. */
export function stageTypesRepo(tmp) {
  const staged = (rel) => path.join(tmp, rel);
  for (const rel of STAGED_SCRIPTS) {
    fs.mkdirSync(path.dirname(staged(rel)), {recursive: true});
    fs.copyFileSync(path.join(root, rel), staged(rel));
  }
  fs.mkdirSync(path.dirname(staged(SCHEMA_INPUT)), {recursive: true});
  fs.writeFileSync(staged(SCHEMA_INPUT), tinySnapshot());
  // Stands in for the lockfile-pinned binary; shell builtins only, so it runs
  // with an empty PATH. Arguments: <schema> --output <file>.
  fs.mkdirSync(path.dirname(staged(GENERATOR_BIN)), {recursive: true});
  fs.writeFileSync(staged(GENERATOR_BIN), [
    '#!/bin/sh',
    'set -eu',
    '[ "$2" = "--output" ]',
    'echo "// fake openapi-typescript output" > "$3"',
    '',
  ].join('\n'));
  fs.chmodSync(staged(GENERATOR_BIN), 0o755);
  return staged;
}
