/**
 * Derive route-debt views in memory from the per-family fragments (#6893).
 *
 * AIP-shape debt and v1 dispositions are declared in the fragment that owns
 * the family, so two families resolving unrelated debt edit different files.
 * The residual catalogue baseline may declare debt for operations that are
 * not yet in a fragment. Nothing is generated or committed: guards call these
 * functions at check time.
 */
import {existsSync, readFileSync, readdirSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

import {
  KNOWN_METHODS,
  V2_PREFIX,
  classifyV2Path,
} from './aip_v2_shape_classifier.mjs';
import {loadFragments} from './route_inventory.mjs';

export const FRAGMENTS_DIR = 'docs/api/route-fragments';
export const CATALOGUE_BASELINE_PATH = 'docs/api/route-catalogue-baseline.json';
export const DEFAULT_ROOT = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  '..',
);

const OBJECT_TAG = '[object Object]';
const STRING_TAG = '[object String]';

function isObject(value) {
  return value !== null && Object.prototype.toString.call(value) === OBJECT_TAG;
}

function isString(value) {
  return Object.prototype.toString.call(value) === STRING_TAG;
}

function readJson(file) {
  return JSON.parse(readFileSync(file, 'utf8'));
}

function stableJson(value) {
  if (Array.isArray(value)) {
    return `[${value.map(stableJson).join(',')}]`;
  }
  if (isObject(value)) {
    const keys = Object.keys(value).sort();
    return `{${keys.map(key => `${JSON.stringify(key)}:${stableJson(value[key])}`).join(',')}}`;
  }
  return JSON.stringify(value);
}

function fragmentFiles(root) {
  const directory = path.join(root, FRAGMENTS_DIR);
  if (!existsSync(directory)) return [];
  return readdirSync(directory)
    .filter(name => name.endsWith('.json'))
    .sort();
}

function asArray(value, source) {
  if (value === undefined) return [];
  if (!Array.isArray(value)) {
    throw new Error(`${source} must be an array`);
  }
  return value;
}

function normalizeAipDebtEntry(entry, source) {
  if (!isObject(entry)) {
    throw new Error(`${source} must be an object`);
  }
  const method = String(entry.method ?? '').toUpperCase();
  const apiPath = String(entry.path ?? '');
  if (!KNOWN_METHODS.has(method) || !apiPath.startsWith(`${V2_PREFIX}/`)) {
    throw new Error(`${source}: entry must be a ${V2_PREFIX} METHOD path`);
  }
  const owner = entry.owning_issue;
  if (!Number.isInteger(owner) || owner <= 0) {
    // Every exemption must name the issue that retires it; anonymous
    // exemptions would hide debt instead of tracking it.
    throw new Error(`${source} (${method} ${apiPath}) needs an owning_issue`);
  }
  const declaredReason = isString(entry.reason) ? entry.reason.trim() : '';
  const reason = declaredReason || classifyV2Path(method, apiPath).join(',');
  if (reason === '') {
    throw new Error(`${source} (${method} ${apiPath}) needs a reason`);
  }
  return {method, path: apiPath, owning_issue: owner, reason};
}

/**
 * Read the AIP-shape debt declared by one fragment or catalogue document.
 *
 * @param {object} document Parsed route source document.
 * @param {string} source Repository-relative source name for errors.
 * @returns {Array<{method: string, path: string, owning_issue: number, reason: string}>}
 */
export function collectAipDebtEntries(document, source) {
  return asArray(document?.aip_shapes_baseline, `${source}.aip_shapes_baseline`)
    .map((entry, index) =>
      normalizeAipDebtEntry(entry, `${source}.aip_shapes_baseline[${index}]`));
}

/**
 * Derive the accepted AIP-shape debt from explicit source paths. The legacy
 * standalone baseline file is not read.
 *
 * @param {string} fragmentsDirectory Directory of per-family fragments.
 * @param {string} [catalogueBaselineFile] Residual catalogue baseline file.
 * @returns {{schema_version: number, entries: Array<{method: string, path: string, owning_issue: number, reason: string}>}}
 */
export function loadAipDebt(fragmentsDirectory, catalogueBaselineFile) {
  const entries = [];
  const seen = new Set();
  const add = (source, document) => {
    for (const entry of collectAipDebtEntries(document, source)) {
      const key = `${entry.method} ${entry.path}`;
      if (seen.has(key)) {
        throw new Error(`${source}: duplicate AIP-shape debt entry ${key}`);
      }
      seen.add(key);
      entries.push(entry);
    }
  };
  const names = existsSync(fragmentsDirectory)
    ? readdirSync(fragmentsDirectory).filter(name => name.endsWith('.json')).sort()
    : [];
  for (const name of names) {
    add(
      `${fragmentsDirectory}/${name}`,
      readJson(path.join(fragmentsDirectory, name)),
    );
  }
  if (catalogueBaselineFile && existsSync(catalogueBaselineFile)) {
    add(catalogueBaselineFile, readJson(catalogueBaselineFile));
  }
  entries.sort((left, right) =>
    `${left.path} ${left.method}`.localeCompare(`${right.path} ${right.method}`));
  return {schema_version: 1, entries};
}

/**
 * Derive the accepted AIP-shape debt for one repository root.
 *
 * @param {string} root Repository root or hermetic fixture root.
 * @returns {{schema_version: number, entries: Array<{method: string, path: string, owning_issue: number, reason: string}>}}
 */
export function deriveAipBaseline(root = DEFAULT_ROOT) {
  return loadAipDebt(
    path.join(root, FRAGMENTS_DIR),
    path.join(root, CATALOGUE_BASELINE_PATH),
  );
}

function emptyDispositions() {
  return {
    families: [],
    overrides: {},
    retired_cross_references: [],
    known_unowned_baseline: [],
    known_stale_callers: [],
  };
}

function mergeDispositions(target, document, source) {
  const value = document?.v1_dispositions;
  if (value === undefined) return;
  if (!isObject(value)) {
    throw new Error(`${source}.v1_dispositions must be an object`);
  }
  const familyPrefixes = new Set(target.families.map(family => family.prefix));
  for (const family of asArray(value.families, `${source}.v1_dispositions.families`)) {
    if (!isObject(family) || !isString(family.prefix)) {
      throw new Error(`${source}.v1_dispositions.families entries need a prefix`);
    }
    if (familyPrefixes.has(family.prefix)) {
      throw new Error(`${source}: duplicate disposition family ${family.prefix}`);
    }
    familyPrefixes.add(family.prefix);
    target.families.push(family);
  }
  const overrides = value.overrides ?? {};
  if (!isObject(overrides)) {
    throw new Error(`${source}.v1_dispositions.overrides must be an object`);
  }
  for (const [key, override] of Object.entries(overrides)) {
    if (Object.hasOwn(target.overrides, key)) {
      throw new Error(`${source}: duplicate disposition override ${key}`);
    }
    target.overrides[key] = override;
  }
  const retiredKeys = new Set(
    target.retired_cross_references.map(reference =>
      `${String(reference.method).toUpperCase()} ${reference.path}`),
  );
  for (const reference of asArray(
    value.retired_cross_references,
    `${source}.v1_dispositions.retired_cross_references`,
  )) {
    if (!isObject(reference) || !isString(reference.method) || !isString(reference.path)) {
      throw new Error(`${source}.v1_dispositions.retired_cross_references entries need method and path`);
    }
    const key = `${reference.method.toUpperCase()} ${reference.path}`;
    if (retiredKeys.has(key)) {
      throw new Error(`${source}: duplicate retired cross-reference ${key}`);
    }
    retiredKeys.add(key);
    target.retired_cross_references.push(reference);
  }
  for (const key of asArray(
    value.known_unowned_baseline,
    `${source}.v1_dispositions.known_unowned_baseline`,
  )) {
    if (!isString(key)) {
      throw new Error(`${source}.v1_dispositions.known_unowned_baseline entries must be strings`);
    }
    target.known_unowned_baseline.push(key);
  }
  for (const caller of asArray(
    value.known_stale_callers,
    `${source}.v1_dispositions.known_stale_callers`,
  )) {
    if (!isObject(caller) || !isString(caller.method) || !isString(caller.path)) {
      throw new Error(`${source}.v1_dispositions.known_stale_callers entries need method and path`);
    }
    const key = `${caller.method.toUpperCase()} ${caller.path}`;
    const existing = target.known_stale_callers.find(candidate =>
      `${candidate.method.toUpperCase()} ${candidate.path}` === key);
    if (existing !== undefined) {
      if (stableJson(existing) !== stableJson(caller)) {
        // A redeclaration with different bytes would otherwise be dropped
        // silently, hiding an owner or payload change.
        throw new Error(`${source}: conflicting duplicate known_stale_caller ${key}`);
      }
      continue;
    }
    target.known_stale_callers.push(caller);
  }
}

/**
 * Derive the v1 disposition view from fragments plus the residual catalogue
 * baseline. The legacy standalone baseline file is not read.
 *
 * @param {string} root Repository root or hermetic fixture root.
 * @returns {{families: object[], overrides: object, retired_cross_references: object[], known_unowned_baseline: string[], known_stale_callers: object[]}}
 */
export function deriveDispositions(root = DEFAULT_ROOT) {
  const result = emptyDispositions();
  for (const fragment of loadFragments(root)) {
    const source = `${FRAGMENTS_DIR}/${fragment.file}`;
    mergeDispositions(result, fragment.raw, source);
  }
  const cataloguePath = path.join(root, CATALOGUE_BASELINE_PATH);
  if (existsSync(cataloguePath)) {
    mergeDispositions(result, readJson(cataloguePath), CATALOGUE_BASELINE_PATH);
  }
  // Families are consumed first-match, so longest (most specific) prefix
  // first; lexicographic order would let an umbrella shadow a specific family.
  result.families.sort((left, right) =>
    right.prefix.length - left.prefix.length
    || left.prefix.localeCompare(right.prefix));
  result.retired_cross_references.sort((left, right) =>
    `${left.path} ${left.method}`.localeCompare(`${right.path} ${right.method}`));
  result.overrides = Object.fromEntries(
    Object.entries(result.overrides).sort(([left], [right]) => left.localeCompare(right)),
  );
  result.known_unowned_baseline = [...new Set(result.known_unowned_baseline)].sort();
  result.known_stale_callers.sort((left, right) =>
    `${left.path} ${left.method}`.localeCompare(`${right.path} ${right.method}`));
  return result;
}
