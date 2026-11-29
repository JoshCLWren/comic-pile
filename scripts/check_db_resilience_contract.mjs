#!/usr/bin/env node
/**
 * CI guard for the API-wide database resilience contract (#6039).
 *
 * The shared deadline installed by `bound_request` is only useful if live code
 * actually uses the canonical abstraction. This checker fails when production
 * Rust code acquires a pool connection directly (bypassing `db::checkout` and
 * its bounded recovery/probe) or resets a fresh `state.request_timeout` per
 * database phase instead of reading the shared `db::db_budget`. Test code is
 * excluded: fixtures may hold sockets directly to inject faults.
 *
 * Node is used to match the existing native route/DB-test guards; the Rust
 * test harness is itself one of the things being guarded.
 */
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import {fileURLToPath} from 'node:url';
import {buildInventory, INVENTORY_PATH} from './generate_db_resilience_inventory.mjs';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SRC_DIR = path.join('native', 'roll-service', 'src');
const CANONICAL_ACQUIRE = path.join(SRC_DIR, 'db.rs').split(path.sep).join('/');

/** Required #6039 recovery invariants that must remain visible in db.rs. */
const REQUIRED_DB_INVARIANTS = [
  ['enum DbFailureClass', /enum DbFailureClass\b/],
  ['wait/create/recycle classification', /TimeoutType::Wait[\s\S]*TimeoutType::Create[\s\S]*TimeoutType::Recycle/],
  ['connection/transport classification', /is_transport_failure\(&error\)/],
  ['permanent pool variants are not retried', /PoolError::Closed[\s\S]*PoolError::NoRuntimeSpecified/],
  ['shared deadline across phases', /db_budget\(state\)/],
  ['bounded attempt budget', /CHECKOUT_ATTEMPTS/],
  ['full-jitter backoff', /rand::random::<u64>\(\)/],
  ['structured warning recovery log', /tracing::warn!\([^;]*remaining_ms/s],
  ['explicit retry decision', /fn retryable\(&self\)/],
  ['failed-probe socket disposal', /Object::take\(connection\)/],
];

/** Strip trailing `#[cfg(test)] mod ... { ... }` blocks from a source file. */
export function productionSource(source) {
  const testModule = /^[ \t]*#\[cfg\(test\)\][ \t]*\r?\n[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+\w+[ \t]*\{/m;
  const match = testModule.exec(source);
  return match ? source.slice(0, match.index) : source;
}

/**
 * Files whose production source may perform documented non-canonical DB access.
 * Each entry must have a concrete reason; the guard still reports unexpected
 * patterns in these files.
 */
const DOCUMENTED_EQUIVALENT_FILES = new Map([
  [
    path.join(SRC_DIR, 'db.rs').split(path.sep).join('/'),
    {allow: ['pool.get', 'pool.status'], reason: 'canonical resilience implementation'},
  ],
  [
    path.join(SRC_DIR, 'lib.rs').split(path.sep).join('/'),
    {allow: ['Pool::builder'], reason: 'process startup builds the shared pool once'},
  ],
  [
    path.join(SRC_DIR, 'test_support.rs').split(path.sep).join('/'),
    {
      allow: ['tokio_postgres::connect', 'Pool::builder'],
      reason: 'test infrastructure compiled in-crate; not a production request path',
    },
  ],
]);

const BYPASS_PATTERNS = [
  {
    pattern: /\.pool\.get\s*\(/,
    label: 'direct pool acquisition bypasses db::checkout (bounded recovery + probe)',
    allow: 'pool.get',
  },
  {
    pattern: /\.pool\.try_get\s*\(/,
    label: 'direct pool.try_get bypasses db::checkout (bounded recovery + probe)',
    allow: 'pool.try_get',
  },
  {
    pattern: /\.pool\.get_owned\s*\(/,
    label: 'direct pool.get_owned bypasses db::checkout (bounded recovery + probe)',
    allow: 'pool.get_owned',
  },
  {
    pattern: /\btokio_postgres::connect\s*\(/,
    label: 'direct tokio_postgres::connect bypasses the canonical pooled resilience contract',
    allow: 'tokio_postgres::connect',
  },
  {
    pattern: /\bdeadpool_postgres::Pool::builder\s*\(/,
    label: 'direct Pool::builder creates a pool outside the canonical startup/config path',
    allow: 'Pool::builder',
  },
];

/**
 * Find production-code violations in one Rust source file.
 *
 * @param {string} source Full Rust source.
 * @param {string} file Repository-relative path of the file.
 * @returns {string[]} Human-readable findings, each with a line number.
 */
export function findBypasses(source, file) {
  const findings = [];
  const prod = productionSource(source);
  const documented = DOCUMENTED_EQUIVALENT_FILES.get(file);
  prod.split(/\r?\n/).forEach((line, index) => {
    const where = `${file}:${index + 1}`;
    for (const {pattern, label, allow} of BYPASS_PATTERNS) {
      if (pattern.test(line) && !(documented?.allow.includes(allow))) {
        findings.push(`${where}: ${label}`);
      }
    }
  });
  const timeoutPattern = /tokio::time::timeout\(\s*state\.request_timeout\b/g;
  for (const match of prod.matchAll(timeoutPattern)) {
    const line = prod.slice(0, match.index).split(/\r?\n/).length;
    findings.push(
      `${file}:${line}: per-phase timeout resets the request budget; use db::db_budget(state)`,
    );
  }
  return findings;
}

/**
 * Check the repository (or an injected fixture root) for contract violations.
 *
 * @param {string} root Repository root.
 * @returns {string[]} All findings, including missing contract invariants.
 */
export function checkDbResilienceContract(root = REPO_ROOT) {
  const srcRoot = path.join(root, SRC_DIR);
  const findings = [];
  const sources = new Map();

  function walk(directory) {
    for (const entry of fs.readdirSync(directory, {withFileTypes: true})) {
      const absolute = path.join(directory, entry.name);
      if (entry.isDirectory()) {
        walk(absolute);
      } else if (entry.isFile() && entry.name.endsWith('.rs')) {
        const relative = path.relative(root, absolute).split(path.sep).join('/');
        const source = fs.readFileSync(absolute, 'utf8');
        sources.set(relative, source);
        findings.push(...findBypasses(source, relative));
      }
    }
  }
  walk(srcRoot);

  const lib = sources.get(path.join(SRC_DIR, 'lib.rs').split(path.sep).join('/')) ?? '';
  const db = sources.get(CANONICAL_ACQUIRE) ?? '';
  if (!/REQUEST_DEADLINE\.scope\(/.test(productionSource(lib))) {
    findings.push(`${SRC_DIR}/lib.rs: bound_request must install the shared REQUEST_DEADLINE`);
  }
  for (const phase of ['checkout', 'acquire', 'probe', 'query_one_optional']) {
    const start = db.indexOf(`fn ${phase}(`);
    if (start === -1) {
      findings.push(`${CANONICAL_ACQUIRE}: missing canonical phase ${phase}`);
      continue;
    }
    const end = db.indexOf('\n}', start);
    const body = end === -1 ? db.slice(start) : db.slice(start, end);
    if (!/db_budget\(state\)/.test(body)) {
      findings.push(`${CANONICAL_ACQUIRE}: ${phase} must draw from db_budget(state)`);
    }
  }

  // A6/F1 regression: acquisition must re-enter the bounded recovery loop,
  // never exit it with `?` before the retry classification runs.
  const recoverStart = db.indexOf('async fn recover(');
  if (recoverStart !== -1) {
    const recoverEnd = db.indexOf('\n}', recoverStart);
    const body = recoverEnd === -1 ? db.slice(recoverStart) : db.slice(recoverStart, recoverEnd);
    if (/acquire\(state[^)]*\)\.await\?/.test(body)) {
      findings.push(`${CANONICAL_ACQUIRE}: recover() exits on a transient acquisition error`);
    }
    if (!/match acquire\(state,/.test(body)) {
      findings.push(`${CANONICAL_ACQUIRE}: recover() must classify acquisition errors`);
    }
  }

  for (const [label, pattern] of REQUIRED_DB_INVARIANTS) {
    if (!pattern.test(db)) {
      findings.push(`${CANONICAL_ACQUIRE}: missing ${label}`);
    }
  }

  // API-wide coverage evidence (A9/A10/A11/A19): the inventory must be derived
  // from the live native router and every family must inherit identical guarantees.
  const inventoryFile = path.join(root, INVENTORY_PATH);
  let inventory;
  try {
    inventory = JSON.parse(fs.readFileSync(inventoryFile, 'utf8'));
  } catch {
    findings.push(`${INVENTORY_PATH}: missing or invalid route-family inventory`);
    return findings;
  }
  let expected;
  try {
    expected = buildInventory(root);
  } catch {
    findings.push(`${INVENTORY_PATH}: native router routes are missing or invalid`);
    return findings;
  }
  if (JSON.stringify(inventory) !== JSON.stringify(expected)) {
    findings.push(`${INVENTORY_PATH}: stale; regenerate from the live native router`);
  }
  if (inventory.summary?.covered_routes !== inventory.summary?.live_routes) {
    findings.push(`${INVENTORY_PATH}: a live database-backed route is not covered by a family`);
  }
  const canonical = JSON.stringify(inventory.canonical_guarantees);
  const documented = new Set(
    (inventory.documented_equivalents ?? []).map(entry => String(entry.pattern ?? '')),
  );
  for (const required of ['db::checkout(', 'db::db_budget(']) {
    if (!documented.has(required)) {
      findings.push(`${INVENTORY_PATH}: documented_equivalents must include ${required}`);
    }
  }
  for (const family of inventory.route_families ?? []) {
    if (JSON.stringify(family.guarantees) !== canonical) {
      findings.push(`${INVENTORY_PATH}: ${family.family} does not inherit identical guarantees`);
    }
    if (!Array.isArray(family.operation_semantics) || family.operation_semantics.length === 0) {
      findings.push(`${INVENTORY_PATH}: ${family.family} has no operation semantics`);
    }
    if (!Array.isArray(family.handler_modules) || family.handler_modules.length === 0) {
      findings.push(`${INVENTORY_PATH}: ${family.family} missing source-derived handler_modules`);
    }
    const observed = family.observed_access_patterns ?? [];
    if (!Array.isArray(observed)) {
      findings.push(`${INVENTORY_PATH}: ${family.family} observed_access_patterns must be an array`);
      continue;
    }
    for (const pattern of observed) {
      if (String(pattern).startsWith('DIRECT:')) {
        findings.push(
          `${INVENTORY_PATH}: ${family.family} has undocumented direct DB access ${pattern}`,
        );
      }
    }
  }
  const classes = new Map(
    (inventory.failure_classification_and_recovery ?? []).map(row => [row.class, row]),
  );
  for (const [name, transient] of [
    ['wait', true], ['create', true], ['recycle', true], ['connect', true], ['probe', true],
    ['permanent', false], ['deadline', false], ['unknown-commit', false],
  ]) {
    const row = classes.get(name);
    if (!row || row.transient !== transient || !row.recovery) {
      findings.push(`${INVENTORY_PATH}: incomplete failure-class row ${name}`);
    }
  }
  const phases = new Set((inventory.retry_boundaries ?? []).map(row => row.phase));
  for (const phase of ['acquire', 'probe', 'statement-read', 'transaction-write', 'ambiguous-commit']) {
    if (!phases.has(phase)) {
      findings.push(`${INVENTORY_PATH}: missing operation-semantic retry boundary ${phase}`);
    }
  }
  const writeBoundaries = (inventory.retry_boundaries ?? []).filter(
    row => row.phase === 'transaction-write' || row.phase === 'ambiguous-commit',
  );
  if (writeBoundaries.some(row => row.replays_handler_sql !== false)) {
    findings.push(`${INVENTORY_PATH}: write replay must never be allowed`);
  }
  return findings;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const findings = checkDbResilienceContract();
  if (findings.length > 0) {
    console.error('Database resilience contract violations (#6039):');
    for (const finding of findings) {
      console.error(`  - ${finding}`);
    }
    process.exitCode = 1;
  } else {
    console.log('Database resilience contract: all live paths use the shared budget.');
  }
}
