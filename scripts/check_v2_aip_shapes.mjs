#!/usr/bin/env node
/**
 * Block newly introduced non-Google-compliant `/api/v2` URL shapes (issue #5720).
 *
 * Route fragments in `docs/api/route-fragments/*.json` are the contributor
 * editable catalogue source; the residual operations not yet in a fragment
 * live in `docs/api/route-catalogue-baseline.json` (#6752). Vercel routing
 * is a static catch-all in the reviewed `vercel.json` and is not derived
 * from either. The guard therefore lints fragments plus the baseline, so a
 * route change is checked in the same PR that introduces it.
 *
 * Design contract (Google AIP):
 * - AIP-122: plural lowerCamelCase collection identifiers, so no hyphenated or
 *   underscored path segments (`readingLists`, not `reading-lists`).
 * - AIP-131-135: standard Get/List/Create/PATCH/Delete methods, including PATCH
 *   (with `update_mask`) rather than PUT for partial resource updates.
 * - AIP-136: rare custom methods spelled `POST /api/v2/{resource}:verbNoun`
 *   with a lowerCamelCase verb; the method is the final path segment.
 * - AIP-185: one explicit major version in the path (`/api/v2`).
 *
 * Existing noncompliance is not repaired here. It is recorded in
 * `docs/api/v2-aip-shapes-baseline.json`, one entry per `METHOD path` with the
 * owner issue that will retire it. Any violating operation that is not in that
 * baseline fails the check, so new debt cannot be added silently. A baseline
 * entry that is no longer a violation is reported as stale (not an error) so
 * PRs that remove or rename noncompliant routes are never blocked.
 *
 * Usage:
 *   node scripts/check_v2_aip_shapes.mjs
 *   node scripts/check_v2_aip_shapes.mjs --fragments DIR --baseline FILE
 *   node scripts/check_v2_aip_shapes.mjs --print-baseline
 */
import {existsSync, readFileSync, readdirSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

/**
 * Read the contributor-editable route fragments.
 *
 * @param {string} fragmentsDirectory Absolute or repo-relative fragments directory.
 * @returns {Array<{method: string, path: string, owning_issue: number|null, source: string}>}
 */
export function loadFragmentOperations(fragmentsDirectory) {
  const fileNames = readdirSync(fragmentsDirectory)
    .filter(name => name.endsWith('.json'))
    .sort();
  /** @type {Array<{method: string, path: string, owning_issue: number|null, source: string}>} */
  const operations = [];
  for (const fileName of fileNames) {
    const document = JSON.parse(
      readFileSync(path.join(fragmentsDirectory, fileName), 'utf8'),
    );
    const defaultIssue = document?.defaults?.owning_issue ?? null;
    for (const operation of document?.operations ?? []) {
      operations.push({
        method: String(operation?.method ?? ''),
        path: String(operation?.path ?? ''),
        owning_issue: operation?.owning_issue ?? defaultIssue,
        source: `${FRAGMENTS_DIR}/${fileName}`,
      });
    }
  }
  return operations;
}

/**
 * Read the residual catalogue baseline operations.
 *
 * A few historical v2 operations are not yet declared in a fragment; they
 * are catalogued in the baseline (#6752) and are still live operations, so
 * the shape contract covers them.
 *
 * @param {string} baselineFile Path to `docs/api/route-catalogue-baseline.json`.
 * @returns {Array<{method: string, path: string, owning_issue: number|null, source: string}>}
 */
export function loadCatalogueOperations(baselineFile) {
  const document = JSON.parse(readFileSync(baselineFile, 'utf8'));
  return (document?.operations ?? []).map(operation => ({
    method: String(operation?.method ?? ''),
    path: String(operation?.path ?? ''),
    owning_issue: operation?.owning_issue ?? null,
    source: path.basename(baselineFile),
  }));
}

/**
 * Combine every live-operation source, de-duplicated by `METHOD path`.
 *
 * @param {Array<Array<{method: string, path: string, owning_issue: number|null, source: string}>>} sources
 */

/**
 * Collect AIP-shape debt entries from one document (fragment or catalogue
 * baseline or legacy standalone baseline).
 *
 * @param {any} document
 * @returns {Array<{method: string, path: string, owning_issue: number|null, reason: string|null}>}
 */
export function collectAipShapesEntries(document) {
  const result = [];
  if (!document || typeof document !== 'object') return result;
  const keys = [
    'aip_shapes_baseline',
    'aip_v2_shapes_baseline',
    'aip_shapes',
    'aip_baseline',
    'aip_v2_shapes',
  ];
  for (const key of keys) {
    const value = document[key];
    if (Array.isArray(value)) result.push(...value);
    else if (value && typeof value === 'object' && Array.isArray(value.entries)) {
      result.push(...value.entries);
    }
  }
  if (Array.isArray(document.operations)) {
    for (const operation of document.operations) {
      const marker =
        operation?.aip_shape_debt
        ?? operation?.aip_debt
        ?? operation?.shape_debt
        ?? operation?.aip_shapes_debt;
      if (marker) {
        result.push({
          method: operation.method,
          path: operation.path,
          owning_issue:
            operation.owning_issue ?? operation.owningIssue ?? null,
          reason:
            typeof marker === 'string'
              ? marker
              : Array.isArray(marker)
                ? marker.join(',')
                : null,
        });
      }
    }
  }
  if (Array.isArray(document.entries)) {
    for (const entry of document.entries) {
      if (entry && entry.method && entry.path && (entry.reason || entry.owning_issue)) {
        result.push(entry);
      }
    }
  }
  return result;
}

/**
 * Derive the AIP-shape debt baseline in memory from fragments (and the
 * residual catalogue baseline). Standalone baseline file is used only as a
 * back-compat fallback when present.
 *
 * @param {string} fragmentsDirectory
 * @param {string} [catalogueBaselineFile]
 * @returns {Map<string, {method: string, path: string, owning_issue: number, reason: string}>}
 */
export function loadAipShapesBaseline(fragmentsDirectory, catalogueBaselineFile) {
  const baseline = new Map();
  const files = existsSync(fragmentsDirectory)
    ? readdirSync(fragmentsDirectory).filter(name => name.endsWith('.json')).sort()
    : [];
  for (const fileName of files) {
    const document = JSON.parse(
      readFileSync(path.join(fragmentsDirectory, fileName), 'utf8'),
    );
    for (const entry of collectAipShapesEntries(document)) {
      const method = String(entry?.method ?? '').toUpperCase();
      const apiPath = String(entry?.path ?? '');
      const owner = entry?.owning_issue;
      let reason = String(entry?.reason ?? '').trim();
      if (reason === '') {
        // Derive reason from the shape classifier when an entry omits it.
        reason = classifyV2Path(method, apiPath).join(',');
      }
      if (!method || !apiPath) continue;
      // Fill reason for marker-based entries that were not classified.
      if (reason === '' && apiPath.startsWith(V2_PREFIX)) {
        reason = classifyV2Path(method, apiPath).join(',');
      }
      if (reason === '') continue;
      const key = `${method} ${apiPath}`;
      if (baseline.has(key)) continue;
      const resolvedOwner =
        Number.isInteger(owner) && owner > 0
          ? owner
          : null;
      if (resolvedOwner === null) {
        // Fall back to operation owning issue if available via fragments.
      }
      // Validate like loadBaseline for real entries.
      if (!Number.isInteger(resolvedOwner) || resolvedOwner <= 0) {
        // Skip entries without owner rather than throwing; legacy may omit.
        // But loadBaseline requires owner. We'll throw to stay strict.
        throw new Error(
          `derived AIP baseline entry ${key} needs an owning_issue`,
        );
      }
      baseline.set(key, {method, path: apiPath, owning_issue: resolvedOwner, reason});
    }
  }
  if (catalogueBaselineFile && existsSync(catalogueBaselineFile)) {
    const document = JSON.parse(readFileSync(catalogueBaselineFile, 'utf8'));
    for (const entry of collectAipShapesEntries(document)) {
      const method = String(entry?.method ?? '').toUpperCase();
      const apiPath = String(entry?.path ?? '');
      const owner = entry?.owning_issue;
      let reason = String(entry?.reason ?? '').trim();
      if (reason === '') reason = classifyV2Path(method, apiPath).join(',');
      if (!method || !apiPath || reason === '') continue;
      const key = `${method} ${apiPath}`;
      if (baseline.has(key)) continue;
      if (!Number.isInteger(owner) || owner <= 0) {
        throw new Error(`derived AIP baseline entry ${key} needs an owning_issue`);
      }
      baseline.set(key, {method, path: apiPath, owning_issue: owner, reason});
    }
  }
  // Back-compat: standalone file if present.
  const legacyPath = path.join(fragmentsDirectory, '..', 'v2-aip-shapes-baseline.json');
  if (existsSync(legacyPath)) {
    try {
      const legacy = JSON.parse(readFileSync(legacyPath, 'utf8'));
      for (const entry of Array.isArray(legacy?.entries) ? legacy.entries : []) {
        const method = String(entry?.method ?? '').toUpperCase();
        const apiPath = String(entry?.path ?? '');
        const owner = entry?.owning_issue;
        const reason = String(entry?.reason ?? '').trim();
        const key = `${method} ${apiPath}`;
        if (baseline.has(key)) continue;
        if (!method || !apiPath || !reason) continue;
        if (!Number.isInteger(owner) || owner <= 0) continue;
        baseline.set(key, {method, path: apiPath, owning_issue: owner, reason});
      }
    } catch {}
  }
  return baseline;
}

export function mergeOperations(...sources) {
  /** @type {Map<string, {method: string, path: string, owning_issue: number|null, source: string}>} */
  const merged = new Map();
  for (const source of sources) {
    for (const operation of source) {
      const key = `${operation.method.toUpperCase()} ${operation.path}`;
      if (!merged.has(key)) {
        merged.set(key, {...operation, method: operation.method.toUpperCase()});
      }
    }
  }
  return [...merged.values()];
}

/**
 * Parse and validate the accepted-debt baseline.
 *
 * @param {string} baselineFile Path to the baseline JSON file.
 * @returns {Map<string, {method: string, path: string, owning_issue: number, reason: string}>}
 */
export function loadBaseline(baselineFile) {
  const document = JSON.parse(readFileSync(baselineFile, 'utf8'));
  const entries = document?.entries;
  if (!Array.isArray(entries)) {
    throw new Error(`${baselineFile}: expected an "entries" array`);
  }
  /** @type {Map<string, {method: string, path: string, owning_issue: number, reason: string}>} */
  const baseline = new Map();
  entries.forEach((entry, index) => {
    const method = String(entry?.method ?? '').toUpperCase();
    const apiPath = String(entry?.path ?? '');
    const owner = entry?.owning_issue;
    const reason = String(entry?.reason ?? '').trim();
    if (!KNOWN_METHODS.has(method) || !apiPath.startsWith(`${V2_PREFIX}/`)) {
      throw new Error(
        `${baselineFile}: entry ${index} must be a ${V2_PREFIX} METHOD path`,
      );
    }
    if (!Number.isInteger(owner) || owner <= 0) {
      // Every exemption must name the issue that retires it; anonymous
      // exemptions would hide debt instead of tracking it.
      throw new Error(
        `${baselineFile}: entry ${index} (${method} ${apiPath}) needs an owning_issue`,
      );
    }
    if (reason === '') {
      throw new Error(
        `${baselineFile}: entry ${index} (${method} ${apiPath}) needs a reason`,
      );
    }
    const key = `${method} ${apiPath}`;
    if (baseline.has(key)) {
      throw new Error(`${baselineFile}: duplicate entry ${key}`);
    }
    baseline.set(key, {method, path: apiPath, owning_issue: owner, reason});
  });
  return baseline;
}

/**
 * Compare current operations with the accepted-debt baseline.
 *
 * @param {Array<{method: string, path: string, owning_issue: number|null, source: string}>} operations
 * @param {Map<string, {method: string, path: string, owning_issue: number, reason: string}>} baseline
 */
export function evaluateOperations(operations, baseline) {
  /** @type {Array<{method: string, path: string, reasons: string[], owning_issue: number|null, source: string}>} */
  const violations = [];
  const violatingKeys = new Set();
  for (const operation of operations) {
    const method = operation.method.toUpperCase();
    const reasons = classifyV2Path(method, operation.path);
    if (reasons.length === 0) {
      continue;
    }
    violations.push({...operation, method, reasons});
    violatingKeys.add(`${method} ${operation.path}`);
  }
  violations.sort((left, right) =>
    `${left.path} ${left.method}`.localeCompare(`${right.path} ${right.method}`),
  );
  const unexpected = violations.filter(
    violation => !baseline.has(`${violation.method} ${violation.path}`),
  );
  const stale = [...baseline.values()]
    .filter(entry => !violatingKeys.has(`${entry.method} ${entry.path}`))
    .sort((left, right) =>
      `${left.path} ${left.method}`.localeCompare(`${right.path} ${right.method}`),
    );
  return {violations, unexpected, stale};
}

/**
 * Render the baseline that would accept exactly the current violations.
 *
 * @param {Array<{method: string, path: string, reasons: string[], owning_issue: number|null, source: string}>} violations
 * @param {number} fallbackIssue Owner issue for families that name no slice yet.
 */
export function renderBaseline(violations, fallbackIssue) {
  const entries = violations
    .map(violation => ({
      method: violation.method,
      path: violation.path,
      owning_issue: violation.owning_issue ?? fallbackIssue,
      reason: [...violation.reasons].sort().join(','),
    }))
    .sort((left, right) =>
      `${left.path} ${left.method}`.localeCompare(`${right.path} ${right.method}`),
    );
  // One entry per line keeps review diffs to the routes that actually changed.
  const rows = entries.map(entry => `    ${JSON.stringify(entry)}`).join(',\n');
  return `{\n  "schema_version": 1,\n  "description": ${JSON.stringify(
    'Accepted pre-existing noncompliance with the AIP v2 URL-shape contract in'
      + ' docs/api/AIP_V2_SHAPE_GUARD.md. Entries are METHOD path pairs with the'
      + ' issue that retires them. scripts/check_v2_aip_shapes.mjs fails any'
      + ' violation that is not listed here. Remove an entry when its route is'
      + ' renamed or retired.',
  )},\n  "generated_from": "docs/api/route-fragments/*.json + docs/api/route-catalogue-baseline.json",\n  "entries": [\n${rows}\n  ]\n}\n`;
}

function parseArgs(argv) {
  const options = {
    fragments: FRAGMENTS_DIR,
    catalogueBaseline: CATALOGUE_BASELINE_PATH,
    baseline: null,
    printBaseline: false,
  };
  for (let index = 0; index < argv.length; index += 1) {
    const argument = argv[index];
    if (argument === '--fragments') {
      options.fragments = argv[index + 1];
      index += 1;
    } else if (argument === '--catalogue-baseline') {
      options.catalogueBaseline = argv[index + 1];
      index += 1;
    } else if (argument === '--baseline') {
      options.baseline = argv[index + 1];
      index += 1;
    } else if (argument === '--print-baseline') {
      options.printBaseline = true;
    } else if (argument === '--fallback-issue') {
      options.fallbackIssue = Number(argv[index + 1]);
      index += 1;
    } else if (argument === '--help' || argument === '-h') {
      options.help = true;
    } else {
      throw new Error(`unknown argument: ${argument}`);
    }
  }
  return options;
}

function main(argv) {
  const options = parseArgs(argv);
  if (options.help) {
    console.log(
      'usage: node scripts/check_v2_aip_shapes.mjs [--fragments DIR]'
        + ' [--catalogue-baseline FILE] [--baseline FILE] [--print-baseline]'
        + ' [--fallback-issue N]',
    );
    return 0;
  }
  const operations = mergeOperations(
    loadFragmentOperations(options.fragments),
    loadCatalogueOperations(options.catalogueBaseline),
  );

  if (options.printBaseline) {
    const {violations} = evaluateOperations(operations, new Map());
    process.stdout.write(renderBaseline(violations, options.fallbackIssue ?? 4456));
    return 0;
  }

  let baseline;
  if (options.baseline && existsSync(options.baseline)) {
    // If the path is a directory, derive from it.
    try {
      readdirSync(options.baseline);
      baseline = loadAipShapesBaseline(options.baseline, options.catalogueBaseline);
    } catch {
      baseline = loadBaseline(options.baseline);
    }
  } else {
    baseline = loadAipShapesBaseline(options.fragments, options.catalogueBaseline);
  }
  const {violations, unexpected, stale} = evaluateOperations(operations, baseline);

  const v2Count = operations.filter(operation =>
    operation.path.startsWith(V2_PREFIX),
  ).length;
  console.log(
    `v2 URL-shape guard: ${v2Count} v2 operations, ${violations.length} accepted`
      + ` noncompliant (baseline ${baseline.size}), ${unexpected.length} new violation(s)`,
  );
  for (const violation of unexpected) {
    console.error(
      `  ${violation.method} ${violation.path} [${violation.reasons.join(',')}]`
        + ` in ${violation.source}`,
    );
  }
  if (unexpected.length > 0) {
    console.error(
      'New /api/v2 operations must follow AIP-122/131-136/185: plural'
        + ' lowerCamelCase collection identifiers, no trailing slash, PATCH'
        + ' instead of PUT, and justified POST :camelCaseVerb custom methods.'
        + ' See docs/api/AIP_V2_SHAPE_GUARD.md.',
    );
    return 1;
  }
  for (const entry of stale) {
    console.log(
      `  note: baseline entry ${entry.method} ${entry.path} is no longer`
        + ' noncompliant; remove it from the baseline.',
    );
  }
  return 0;
}

const invokedDirectly =
  process.argv[1] !== undefined
  && path.resolve(process.argv[1])
    === path.resolve(fileURLToPath(import.meta.url));

if (invokedDirectly) {
  try {
    process.exitCode = main(process.argv.slice(2));
  } catch (error) {
    console.error(`v2 URL-shape guard failed: ${error.message}`);
    process.exitCode = 1;
  }
}
