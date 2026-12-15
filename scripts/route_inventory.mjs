#!/usr/bin/env node
/**
 * Derive the route operation catalogue in memory (#6752).
 *
 * Before #6752 the catalogue merged into a tracked generated inventory
 * that a scheduled workflow regenerated in a bot PR after every fragment
 * change. That inventory is deleted. The catalogue is now derived at
 * check time from two reviewed sources and nothing generated is committed:
 *
 *   - contributor-owned fragments in `docs/api/route-fragments/*.json`
 *     (each operation merged with its family `defaults`), and
 *   - `docs/api/route-catalogue-baseline.json`, the residual curated
 *     operations not yet declared in a fragment. The baseline documents
 *     its final-deletion owner (#6766) in the file itself.
 *
 * A baseline operation whose path is claimed by a fragment's
 * `owned_path_patterns` is superseded by that fragment's declaration, so
 * migrating an operation into a fragment never duplicates it. Routing is
 * not derived from this catalogue: `vercel.json` forwards every `/api`
 * request to the one native Rust function via a static catch-all, and the
 * Rust router decides what is actually served: the service ingress
 * (`native/roll-service/src/ingress.rs`) delegates every other `/api/*`
 * request to the single inner router (#6754). Guards (live route census, AIP
 * shapes, v1 canonical guidance, final legacy guard) read this derived view.
 */
import {existsSync, readFileSync, readdirSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

export const FRAGMENT_DIR = 'docs/api/route-fragments';
export const CATALOGUE_BASELINE_PATH = 'docs/api/route-catalogue-baseline.json';
export const DEFAULT_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const BUCKETS = ['operations', 'v1_operations', 'unversioned_operations'];
// Fragment declarations of destinations/src regexes were only ever Vercel
// rewrite inputs; the static catch-all owns ingress now, so the derived
// catalogue never carries them.
const STRIPPED_KEYS = new Set(['bucket', 'dest', 'src', 'exclude_from_inventory']);

function readJsonFile(file) {
  return JSON.parse(readFileSync(file, 'utf8'));
}

function fullMatch(pattern, text) {
  return new RegExp(`^(?:${pattern})$`).test(text);
}

/**
 * Load contributor-owned route fragments, merging `defaults` into each
 * operation. Missing directories (hermetic fixtures) yield no fragments.
 */
export function loadFragments(root = DEFAULT_ROOT) {
  const dir = path.join(root, FRAGMENT_DIR);
  if (!existsSync(dir)) return [];
  return readdirSync(dir)
    .filter(name => name.endsWith('.json') && name !== 'vercel-rewrites.json')
    .sort()
    .map(name => {
      const document = readJsonFile(path.join(dir, name));
      const defaults = document?.defaults ?? {};
      const owned = Array.isArray(document?.owned_path_patterns)
        ? document.owned_path_patterns.filter(item => Object.prototype.toString.call(item) === '[object String]')
        : [];
      const operations = (Array.isArray(document?.operations) ? document.operations : [])
        .map(operation => ({...defaults, ...operation}));
      return {file: name, family: document?.family ?? name, owned_path_patterns: owned, operations, raw: document};
    });
}

/** Load the residual curated baseline; absent files (fixtures) are empty. */
export function loadCatalogueBaseline(root = DEFAULT_ROOT) {
  const file = path.join(root, CATALOGUE_BASELINE_PATH);
  if (!existsSync(file)) {
    return {operations: [], v1_operations: [], unversioned_operations: [], retired_legacy_operations: []};
  }
  const document = readJsonFile(file);
  return {
    operations: Array.isArray(document?.operations) ? document.operations : [],
    v1_operations: Array.isArray(document?.v1_operations) ? document.v1_operations : [],
    unversioned_operations: Array.isArray(document?.unversioned_operations) ? document.unversioned_operations : [],
    retired_legacy_operations: Array.isArray(document?.retired_legacy_operations)
      ? document.retired_legacy_operations
      : [],
  };
}

function compareOperations(left, right) {
  if (left.path !== right.path) return left.path < right.path ? -1 : 1;
  if (left.method !== right.method) return left.method < right.method ? -1 : 1;
  return 0;
}

/**
 * Derive the full operation catalogue in memory.
 *
 * @returns {{operations: object[], v1_operations: object[],
 *   unversioned_operations: object[], retired_legacy_operations: object[]}}
 */
export function deriveInventory(root = DEFAULT_ROOT) {
  const fragments = loadFragments(root);
  const baseline = loadCatalogueBaseline(root);
  const ownedPatterns = fragments.flatMap(fragment => fragment.owned_path_patterns);
  const buckets = {};
  for (const bucket of BUCKETS) {
    buckets[bucket] = baseline[bucket]
      .filter(operation => !ownedPatterns.some(pattern => fullMatch(pattern, String(operation.path ?? ''))))
      .map(operation => ({...operation}));
  }
  for (const fragment of fragments) {
    for (const operation of fragment.operations) {
      if (operation?.exclude_from_inventory) continue;
      const bucket = BUCKETS.includes(operation.bucket) ? operation.bucket : 'operations';
      const derived = {};
      for (const [key, value] of Object.entries(operation)) {
        if (!STRIPPED_KEYS.has(key)) derived[key] = value;
      }
      buckets[bucket].push(derived);
    }
  }
  for (const bucket of BUCKETS) {
    const seen = new Set();
    for (const operation of buckets[bucket]) {
      const key = `${operation.method}\0${operation.path}`;
      if (seen.has(key)) {
        throw new Error(`duplicate derived catalogue operation ${operation.method} ${operation.path}`);
      }
      seen.add(key);
    }
    buckets[bucket].sort(compareOperations);
  }
  return {
    operations: buckets.operations,
    v1_operations: buckets.v1_operations,
    unversioned_operations: buckets.unversioned_operations,
    retired_legacy_operations: baseline.retired_legacy_operations,
  };
}

/** All derived operations as one flat list, each tagged with its bucket. */
export function allDerivedOperations(root = DEFAULT_ROOT) {
  const inventory = deriveInventory(root);
  return [
    ...inventory.operations.map(operation => ({...operation, bucket: 'operations'})),
    ...inventory.v1_operations.map(operation => ({...operation, bucket: 'v1_operations'})),
    ...inventory.unversioned_operations.map(operation => ({...operation, bucket: 'unversioned_operations'})),
  ];
}
