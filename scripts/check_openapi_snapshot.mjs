#!/usr/bin/env node
/**
 * Exact-head drift guard for the single committed OpenAPI snapshot.
 *
 * CI regenerates the Rust contracts first (scripts/generate_api_artifacts.mjs
 * --contracts), then runs this check. It never reads the tracked snapshot as an
 * input to generation: the expected document is rendered from the freshly
 * generated contracts and only compared with the committed file.
 *
 * On drift it fails nonzero and prints the exact regeneration command.
 */
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import {DEFAULT_OUTPUT, clientOpenapiSchema, renderOpenapiSchema} from './export_openapi_schema.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

export const REGENERATE_COMMAND = 'pnpm run generate:api-contract';

/**
 * Render the first differing lines of two canonical JSON documents.
 *
 * @param {string} existing - Committed snapshot text.
 * @param {string} rendered - Freshly rendered snapshot text.
 * @param {number} limit - Maximum number of diff lines.
 * @returns {string} Human-readable diff.
 */
export function snapshotDiff(existing, rendered, limit = 90) {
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

/**
 * Compare a committed snapshot file with an expected rendered document.
 *
 * @param {object} options - Comparison options.
 * @param {string} options.root - Repository root.
 * @param {string} options.snapshot - Repository-relative committed snapshot.
 * @param {string} [options.expected] - Expected document; defaults to the
 *   document rendered from the contracts on disk.
 * @param {boolean} options.quiet - Suppress success output.
 * @returns {number} Process exit code.
 */
export function checkSnapshot({root = ROOT, snapshot = DEFAULT_OUTPUT, expected, quiet = false} = {}) {
  const target = path.resolve(root, snapshot);
  const rendered = expected ?? renderOpenapiSchema(clientOpenapiSchema());
  if (!fs.existsSync(target)) {
    console.error(`Committed OpenAPI snapshot is missing: ${snapshot}`);
    console.error(REGENERATE_COMMAND);
    return 1;
  }
  const existing = fs.readFileSync(target, 'utf8');
  if (existing === rendered) {
    if (!quiet) console.log(`Verified committed OpenAPI snapshot: ${snapshot}`);
    return 0;
  }
  console.error(snapshotDiff(existing, rendered));
  console.error(`Committed OpenAPI snapshot is stale: ${snapshot}`);
  console.error(REGENERATE_COMMAND);
  return 1;
}

export function main(options = {}) {
  return checkSnapshot(options);
}

export function parseArgs(argv) {
  const options = {root: ROOT, snapshot: DEFAULT_OUTPUT, quiet: false};
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--snapshot') options.snapshot = argv[++i];
    else if (argv[i] === '--root') options.root = argv[++i];
    else if (argv[i] === '--quiet') options.quiet = true;
    else throw new Error(`unknown argument: ${argv[i]}`);
  }
  return options;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exit(main(parseArgs(process.argv.slice(2))));
  } catch (error) {
    console.error(error.message);
    process.exit(2);
  }
}
