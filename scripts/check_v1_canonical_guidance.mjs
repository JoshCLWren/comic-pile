#!/usr/bin/env node
/**
 * Guard the canonical API guidance against re-instructing new `/api/v1` consumers (#5723).
 *
 * The failure this prevents: `docs/API_V1_CANONICAL.md` once told new client code
 * to call `/api/v1/<family>`, described Python handlers that no longer exist, and
 * cited a contract test that had been deleted. Agents read that file and added new
 * v1 callers.
 *
 * Checks, all deterministic and database-free:
 *
 * 1. Every operation in the live v1 surface (the v1 bucket of the catalogue
 *    derived in memory from the source route fragments plus the residual
 *    baseline, scripts/route_inventory.mjs) is served by native Rust. A
 *    retained v1 path is a compatibility operation, never a surviving Python
 *    handler, and the v2-only catalogue count is not v1 retirement proof.
 * 2. `docs/API_V1_CANONICAL.md` states that same live v1 operation count, so
 *    a retirement PR is checked against its live surface in the same PR —
 *    there is no post-merge regeneration step to wait for (#6752).
 * 3. No active guidance document instructs new code to use v1. Files carrying the
 *    `docs-path-check: historical` marker are archival and are not scanned; the
 *    canonical catalogue itself is always scanned because it is the file that
 *    misdirected agents.
 *
 * Usage: `node scripts/check_v1_canonical_guidance.mjs [--quiet]`
 */
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {deriveInventory} from './route_inventory.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const CATALOGUE_BASELINE_PATH = 'docs/api/route-catalogue-baseline.json';
export const CANONICAL_DOC_PATH = 'docs/API_V1_CANONICAL.md';
export const ROUTE_FRAGMENTS_DIR = 'docs/api/route-fragments';
export const HISTORICAL_MARKER = '<!-- docs-path-check: historical -->';

/** Guidance documents that direct agent and contributor work. */
export const GUIDANCE_DOCS = [
  CANONICAL_DOC_PATH,
  'AGENTS.md',
  'CONTRIBUTING.md',
  'docs/API.md',
  'docs/ARCHITECTURE.md',
  'prompts/agent-next-task.md',
];

/**
 * Imperative patterns that tell a reader to add a new `/api/v1` consumer.
 * Historical prose ("the v1 catalogue is archived"), tests and migration notes are
 * not matched: each pattern requires an instruction verb plus a v1 path.
 */
export const NEW_CONSUMER_PATTERNS = [
  {name: 'must-use-v1', pattern: /\bmust (?:use|call)\b[^.\n]*\/api\/v1\b/i},
  {name: 'new-code-v1', pattern: /\bnew (?:client|frontend|code)\b[^.\n]*\b(?:use|call|target)\b[^.\n]*\/api\/v1\b/i},
  {name: 'canonical-v1-prefix', pattern: /\bcanonical (?:prefix|family|families)\b[^.\n]*\/api\/v1\b/i},
];

const COUNT_STATEMENT = /There are (\d+) retained `\/api\/v1` operations/;

/**
 * Return the retained v1 operations recorded by the live route surface.
 *
 * The catalogue is derived in memory from the current source fragments plus
 * the residual baseline (#6752), so a route-retirement PR is checked against
 * exactly the surface it leaves behind — no bot regeneration is involved.
 */
export function liveV1Operations(root = ROOT) {
  const operations = deriveInventory(root)?.v1_operations;
  if (!Array.isArray(operations)) {
    throw new Error(`${CATALOGUE_BASELINE_PATH}: derived v1_operations is missing`);
  }
  return operations;
}

/** Return whether a value parsed from JSON is a string, without runtime typeof narrowing. */
function isString(value) {
  return Object.prototype.toString.call(value) === '[object String]';
}

/** Runtime label for an inventory operation, accepting either shape used by the generators. */
export function operationRuntime(operation) {
  const runtime = operation?.runtime ?? operation?.ingress_runtime ?? operation?.ingress;
  return isString(runtime) ? runtime : '';
}

/** Find instructions to add a new v1 consumer in one document body. */
export function findV1Instructions(text) {
  const found = [];
  const lines = text.split('\n');
  for (let index = 0; index < lines.length; index += 1) {
    for (const {name, pattern} of NEW_CONSUMER_PATTERNS) {
      if (pattern.test(lines[index])) {
        found.push({line: index + 1, rule: name, text: lines[index].trim().slice(0, 200)});
      }
    }
  }
  return found;
}

export function checkRepository(root = ROOT) {
  const failures = [];
  const operations = liveV1Operations(root);

  for (const operation of operations) {
    const runtime = operationRuntime(operation);
    if (runtime !== 'native-rust') {
      failures.push(
        `${CATALOGUE_BASELINE_PATH}: ${operation?.method ?? '?'} ${operation?.path ?? '?'} is attributed to `
        + `runtime "${runtime || 'unknown'}"; every retained v1 operation must be native-rust`,
      );
    }
  }

  const canonicalPath = path.join(root, CANONICAL_DOC_PATH);
  const canonicalText = fs.readFileSync(canonicalPath, 'utf8');
  const declared = canonicalText.match(COUNT_STATEMENT);
  if (!declared) {
    failures.push(
      `${CANONICAL_DOC_PATH}: expected the live count sentence `
      + `"There are <n> retained \`/api/v1\` operations"; none found`,
    );
  } else if (Number(declared[1]) !== operations.length) {
    failures.push(
      `${CANONICAL_DOC_PATH}: declares ${declared[1]} retained v1 operations but the `
      + `live route surface records ${operations.length}`,
    );
  }

  for (const relative of GUIDANCE_DOCS) {
    const absolute = path.join(root, relative);
    if (!fs.existsSync(absolute)) continue;
    const text = fs.readFileSync(absolute, 'utf8');
    const historical = text.includes(HISTORICAL_MARKER) && relative !== CANONICAL_DOC_PATH;
    if (historical) continue;
    for (const finding of findV1Instructions(text)) {
      failures.push(
        `${relative}:${finding.line}: instructs new v1 consumers (${finding.rule}): ${finding.text}`,
      );
    }
  }

  return {operations, failures};
}

export function main(argv = process.argv.slice(2)) {
  const quiet = argv.includes('--quiet');
  let result;
  try {
    result = checkRepository();
  } catch (error) {
    console.error(`v1 canonical guidance guard: ${error.message}`);
    return 1;
  }
  if (result.failures.length > 0) {
    console.error('v1 canonical guidance guard failed:');
    for (const failure of result.failures) console.error(`  - ${failure}`);
    return 1;
  }
  if (!quiet) {
    console.log(
      `v1 canonical guidance guard passed: ${result.operations.length} retained v1 operations, `
      + 'all native-rust, no active guidance instructing new v1 consumers.',
    );
  }
  return 0;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exit(main());
}
