#!/usr/bin/env node
/**
 * Export ComicPile's client-facing OpenAPI schema deterministically.
 *
 * Node port of scripts/export_openapi_schema.py (#5431). The document is built
 * from three checked-in contracts, so no Python runtime is needed:
 *
 * - native/contracts/python-legacy.openapi.json: frozen snapshot of the
 *   remaining Python-served operations. It only ever shrinks: delete entries
 *   when the matching Python handlers are retired.
 * - native/contracts/same-path-runtime.openapi.json and
 *   native/contracts/v2-runtime.openapi.json: the Rust runtime contracts.
 *
 * Output is byte-identical to the former `json.dumps(indent=2, sort_keys=True,
 * ensure_ascii=False)` rendering (float literals such as `0.0` are preserved).
 */
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {
  isMarkedFloat,
  isObject,
  isString,
  markedFloatText,
  parseJsonPreservingFloats,
  renderOpenapiSchema,
  sortKeysDeep,
} from '../frontend/scripts/openapi-json.mjs';

export {isMarkedFloat, markedFloatText, parseJsonPreservingFloats, renderOpenapiSchema, sortKeysDeep};

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const DEFAULT_OUTPUT = 'frontend/src/generated/openapi.json';
export const PYTHON_LEGACY_CONTRACT = path.join(ROOT, 'native/contracts/python-legacy.openapi.json');
export const NATIVE_RUNTIME_CONTRACT = path.join(ROOT, 'native/contracts/v2-runtime.openapi.json');
export const NATIVE_SAME_PATH_CONTRACT = path.join(ROOT, 'native/contracts/same-path-runtime.openapi.json');
export const NATIVE_OPERATIONS_EXTENSION = 'x-comic-pile-native-operations';
const SCHEMA_REF_PREFIX = '#/components/schemas/';
const CLIENT_EXEMPT_BARE_PATHS = new Set(['/api/metrics']);

export function loadContract(file) {
  return parseJsonPreservingFloats(fs.readFileSync(file, 'utf8'));
}

const clone = (value) => structuredClone(value);

export function isClientSchemaPath(p) {
  if (!p.startsWith('/api/')) return true;
  if (CLIENT_EXEMPT_BARE_PATHS.has(p)) return true;
  return p === '/api/v1' || p === '/api/v2' || p.startsWith('/api/v1/') || p.startsWith('/api/v2/');
}

export function pruneLegacyBarePaths(schema) {
  const paths = schema.paths;
  if (!isObject(paths)) return schema;
  const pruned = Object.fromEntries(Object.entries(paths).filter(([p]) => isClientSchemaPath(p)));
  if (Object.keys(pruned).length === Object.keys(paths).length) return schema;
  return {...schema, paths: pruned};
}

export function rewriteSchemaRefs(value, renames) {
  if (Array.isArray(value)) return value.map((item) => rewriteSchemaRefs(item, renames));
  if (isObject(value)) {
    const rewritten = Object.fromEntries(
      Object.entries(value).map(([k, v]) => [k, rewriteSchemaRefs(v, renames)]),
    );
    const ref = value.$ref;
    if (isString(ref) && ref.startsWith(SCHEMA_REF_PREFIX)) {
      const name = ref.slice(SCHEMA_REF_PREFIX.length);
      if (Object.hasOwn(renames, name)) rewritten.$ref = SCHEMA_REF_PREFIX + renames[name];
    }
    return rewritten;
  }
  return value;
}

function uniqueNativeSchemaName(name, pythonNames, nativeNames, assigned) {
  let candidate = `Native${name}`;
  let suffix = 2;
  while (pythonNames.has(candidate) || nativeNames.has(candidate) || assigned.has(candidate)) {
    candidate = `Native${name}${suffix}`;
    suffix += 1;
  }
  return candidate;
}

const canonical = (value) => JSON.stringify(sortKeysDeep(value));

export function nativeSchemaRenames(pythonSchemas, nativeSchemas) {
  const renames = {};
  const nativeNames = new Set(Object.keys(nativeSchemas));
  let changed = true;
  while (changed) {
    changed = false;
    for (const name of Object.keys(nativeSchemas).sort()) {
      if (Object.hasOwn(renames, name) || !Object.hasOwn(pythonSchemas, name)) continue;
      const rewritten = rewriteSchemaRefs(nativeSchemas[name], renames);
      if (canonical(rewritten) === canonical(pythonSchemas[name])) continue;
      renames[name] = uniqueNativeSchemaName(
        name,
        new Set(Object.keys(pythonSchemas)),
        nativeNames,
        new Set(Object.values(renames)),
      );
      changed = true;
    }
  }
  return renames;
}

export function mergeNativeRuntimeContract(schema, native) {
  const pythonSchemas = {...(schema.components?.schemas ?? {})};
  const nativeSchemas = native.components?.schemas ?? {};
  const renames = nativeSchemaRenames(pythonSchemas, nativeSchemas);

  const mergedSchemas = {...pythonSchemas};
  for (const name of Object.keys(nativeSchemas).sort()) {
    const mergedName = Object.hasOwn(renames, name) ? renames[name] : name;
    const rewritten = rewriteSchemaRefs(nativeSchemas[name], renames);
    const existing = mergedSchemas[mergedName];
    if (existing === undefined) {
      mergedSchemas[mergedName] = rewritten;
    } else if (canonical(existing) !== canonical(rewritten)) {
      throw new Error(
        `native schema '${name}' would overwrite Python schema '${mergedName}' with different content`,
      );
    }
  }

  const mergedPaths = clone(schema.paths ?? {});
  for (const [p, operations] of Object.entries(native.paths ?? {})) {
    mergedPaths[p] ??= {};
    for (const [method, operation] of Object.entries(operations)) {
      mergedPaths[p][method] = rewriteSchemaRefs(operation, renames);
    }
  }

  const components = clone(schema.components ?? {});
  components.schemas = mergedSchemas;
  components.securitySchemes ??= {};
  for (const [name, scheme] of Object.entries(native.components?.securitySchemes ?? {})) {
    if (!Object.hasOwn(components.securitySchemes, name)) components.securitySchemes[name] = clone(scheme);
  }
  return {...schema, paths: mergedPaths, components};
}

/**
 * Native v2 operation membership embedded in the single committed snapshot.
 *
 * The native request client used to select operations from the Rust-produced
 * v2-runtime contract. Keeping the same selection inside the snapshot removes
 * that second committed schema without changing the generated client surface.
 *
 * @param {object} native - Parsed v2-runtime OpenAPI contract.
 * @returns {string[]} Sorted `method path` entries.
 */
export function nativeOperationMembership(native) {
  const operations = new Set();
  for (const [p, item] of Object.entries(native.paths ?? {})) {
    for (const method of Object.keys(item)) operations.add(`${method.toLowerCase()} ${p}`);
  }
  return [...operations].sort();
}

export function clientOpenapiSchema() {
  const nativeRuntime = loadContract(NATIVE_RUNTIME_CONTRACT);
  const native = mergeNativeRuntimeContract(loadContract(NATIVE_SAME_PATH_CONTRACT), nativeRuntime);
  const merged = pruneLegacyBarePaths(mergeNativeRuntimeContract(loadContract(PYTHON_LEGACY_CONTRACT), native));
  return {...merged, [NATIVE_OPERATIONS_EXTENSION]: nativeOperationMembership(nativeRuntime)};
}

function simpleDiff(existing, rendered, limit = 90) {
  const a = existing.split('\n');
  const b = rendered.split('\n');
  const out = [];
  for (let i = 0; i < Math.max(a.length, b.length) && out.length < limit; i += 1) {
    if (a[i] === b[i]) continue;
    if (a[i] !== undefined) out.push(`-${i + 1}: ${a[i]}`);
    if (b[i] !== undefined) out.push(`+${i + 1}: ${b[i]}`);
  }
  return out.join('\n');
}

export function main(argv = process.argv.slice(2)) {
  let output = DEFAULT_OUTPUT;
  let check = false;
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--check') check = true;
    else if (argv[i] === '--output') output = argv[++i];
    else {
      console.error(`unknown argument: ${argv[i]}`);
      return 2;
    }
  }
  const target = path.resolve(ROOT, output);
  const rendered = renderOpenapiSchema(clientOpenapiSchema());
  if (check) {
    const existing = fs.existsSync(target) ? fs.readFileSync(target, 'utf8') : null;
    if (existing === rendered) {
      console.log(`Verified deterministic OpenAPI schema: ${output}`);
      return 0;
    }
    if (existing !== null) console.log(simpleDiff(existing, rendered));
    console.log(`Committed OpenAPI snapshot is stale: ${output}`);
    console.log('pnpm run generate:api-contract');
    return 1;
  }
  fs.mkdirSync(path.dirname(target), {recursive: true});
  fs.writeFileSync(target, rendered, 'utf8');
  console.log(`Wrote deterministic OpenAPI schema: ${output}`);
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exit(main());
}
