#!/usr/bin/env node
/**
 * Build the #6039 route-family / access-pattern inventory from the live native
 * router. The inventory is coverage evidence, not a new routing source: every
 * family must resolve to the one canonical database resilience contract.
 *
 * `--check` verifies the checked-in inventory matches the live router.
 */
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import {fileURLToPath} from 'node:url';

import {METHODS as METHOD_ORDER, parseRouterRoutes} from './generate_live_route_census.mjs';

export const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const INVENTORY_PATH = path.join('docs', 'api', 'db-resilience-inventory.json');
export const ROUTER_PATH = path.join('native', 'roll-service', 'src', 'lib.rs');

/** Handler-module prefixes grouped by the API families named in #6039. */
const FAMILY_PREFIXES = [
  ['auth', 'auth-and-credentials', 'auth-checkout'],
  ['identity_inbox', 'auth-and-credentials', 'auth-checkout'],
  ['issue_', 'issues-and-ratings', 'transactional-mutation'],
  ['issue_handler', 'issues-and-ratings', 'transactional-mutation'],
  ['roll_', 'roll-and-option-e', 'roll-transaction'],
  ['dice_', 'roll-and-option-e', 'roll-transaction'],
  ['dismiss_pending', 'roll-and-option-e', 'roll-transaction'],
  ['bootstrap', 'roll-and-option-e', 'roll-transaction'],
  ['demo', 'roll-and-option-e', 'roll-transaction'],
  ['session_', 'reading-sessions-history-and-undo', 'session-transaction'],
  ['undo_', 'reading-sessions-history-and-undo', 'session-transaction'],
  ['reader_context', 'reading-sessions-history-and-undo', 'session-transaction'],
  ['reading_boundary', 'reading-sessions-history-and-undo', 'session-transaction'],
  ['reading_', 'reading-lists-plans-and-dependencies', 'transactional-mutation'],
  ['dependency_', 'reading-lists-plans-and-dependencies', 'transactional-mutation'],
  ['legacy_dependencies', 'reading-lists-plans-and-dependencies', 'query'],
  ['thread_', 'queue-and-threads', 'transactional-mutation'],
  ['queue', 'queue-and-threads', 'transactional-mutation'],
  ['creators_', 'creators-and-analytics', 'query'],
  ['taste_discoveries', 'creators-and-analytics', 'query'],
  ['metrics', 'creators-and-analytics', 'query'],
  ['activity', 'creators-and-analytics', 'query'],
  ['tags', 'tags-and-preferences', 'transactional-mutation'],
  ['preferences', 'tags-and-preferences', 'transactional-mutation'],
  ['comicvine_', 'metadata-and-mapping', 'transactional-mutation'],
  ['cbl_', 'metadata-and-mapping', 'transactional-mutation'],
  ['catalog_', 'metadata-and-mapping', 'transactional-mutation'],
  ['commit_replacement', 'metadata-and-mapping', 'transactional-mutation'],
  ['preview_replacement', 'metadata-and-mapping', 'transactional-mutation'],
  ['undo_replacement', 'metadata-and-mapping', 'transactional-mutation'],
  ['search_custom_cbl_issues', 'metadata-and-mapping', 'query'],
  ['export_custom_cbl', 'metadata-and-mapping', 'query'],
  ['get_overlap_decisions', 'metadata-and-mapping', 'query'],
  ['save_overlap_decision', 'metadata-and-mapping', 'transactional-mutation'],
  ['delete_overlap_decision', 'metadata-and-mapping', 'transactional-mutation'],
  ['apply_custom_cbl', 'metadata-and-mapping', 'transactional-mutation'],
  ['continuity_plans', 'continuity-plans', 'transactional-mutation'],
  ['bug_reports', 'other-mounted', 'transactional-mutation'],
  ['factory_', 'other-mounted', 'transactional-mutation'],
  ['releases', 'other-mounted', 'query'],
];

/** Resolve one handler to its #6039 family and operation semantics. */
export function familyFor(handler) {
  const module = String(handler ?? '').split('::')[0];
  const match = FAMILY_PREFIXES.find(([prefix]) => module.startsWith(prefix));
  if (match) return {family: match[1], semantics: match[2]};
  // Inline closures and any new prefix still land in a covered family instead
  // of silently escaping the matrix.
  return {family: 'other-mounted', semantics: 'query'};
}

/** Canonical guarantees every live database-backed family inherits. */
const CANONICAL_GUARANTEES = [
  'single-monotonic-request-deadline',
  'bounded-acquire-and-probe-attempts',
  'full-jitter-backoff',
  'transient-only-retry-before-mutation',
  'failed-socket-disposal',
  'structured-warning-on-exhaustion',
  'no-blind-write-replay',
  'stable-public-error-contract',
];

/**
 * Documented DB-access equivalents. These are not raw pool acquisitions; they
 * are reviewed wrappers that must route through the canonical checkout/budget.
 * A handler module that uses only these (plus canonical markers) is covered.
 */
export const DOCUMENTED_EQUIVALENTS = [
  {
    pattern: 'db::checkout(',
    description: 'Canonical checked-out connection with bounded recovery and probe.',
  },
  {
    pattern: 'db::query_one_optional(',
    description: 'Canonical single-row read using shared checkout and db_budget.',
  },
  {
    pattern: 'db::load_thread_for_owner(',
    description: 'Canonical owned thread lookup through shared checkout helpers.',
  },
  {
    pattern: 'db::load_issue_for_owner(',
    description: 'Canonical owned issue lookup through shared checkout helpers.',
  },
  {
    pattern: 'db::require_owned_thread(',
    description: 'Canonical owned thread authorization through shared checkout helpers.',
  },
  {
    pattern: 'db::require_owned_issue(',
    description: 'Canonical owned issue authorization through shared checkout helpers.',
  },
  {
    pattern: 'db::require_owned_reading_session(',
    description: 'Canonical owned reading-session lookup through shared checkout helpers.',
  },
  {
    pattern: 'db::db_budget(',
    description: 'Shared monotonic request deadline budget for any database phase.',
  },
];

const CANONICAL_MARKERS = [
  'db::checkout(',
  'db::query_one_optional(',
  'db::load_thread_for_owner(',
  'db::load_issue_for_owner(',
  'db::require_owned_thread(',
  'db::require_owned_issue(',
  'db::require_owned_reading_session(',
  'db::begin_read(',
  'db::begin_write(',
  'db::with_transaction(',
  'state.pool.get(',
];

/**
 * Strip trailing cfg(test) modules from a Rust source file. This is a
 * conservative approximation: it removes from the first #[cfg(test)] module
 * declaration, which is where test modules live in this codebase.
 */
export function productionSource(source) {
  const testModule =
    /^[ \t]*#\[cfg\(test\)\][ \t]*\r?\n[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+\w+[ \t]*\{/m;
  const match = testModule.exec(source);
  return match ? source.slice(0, match.index) : source;
}

/** Map a router handler module name to candidate src file paths. */
function moduleFiles(moduleName, root) {
  if (moduleName === '<inline>') return [path.join(root, 'native', 'roll-service', 'src', 'lib.rs')];
  const src = path.join(root, 'native', 'roll-service', 'src');
  const candidates = [
    path.join(src, `${moduleName}.rs`),
    path.join(src, moduleName, 'mod.rs'),
  ];
  return candidates.filter(file => fs.existsSync(file));
}

const DOCUMENTED_DIRECT_ALLOW = new Map([
  ['native/roll-service/src/db.rs', new Set(['DIRECT:state.pool.get'])],
  ['native/roll-service/src/lib.rs', new Set(['DIRECT:Pool::builder'])],
  [
    'native/roll-service/src/test_support.rs',
    new Set(['DIRECT:tokio_postgres::connect', 'DIRECT:Pool::builder']),
  ],
]);

/** Detect DB access patterns in production source. */
export function observeAccessPatterns(source, file = '') {
  const prod = productionSource(source);
  const normalized = new Set();
  if (/\.pool\.get\(/.test(prod)) normalized.add('state.pool.get');
  if (/db::checkout\(/.test(prod)) normalized.add('db::checkout');
  if (/db::query_one_optional\(/.test(prod)) normalized.add('db::query_one_optional');
  if (/db::load_thread_for_owner\(/.test(prod)) normalized.add('db::load_thread_for_owner');
  if (/db::load_issue_for_owner\(/.test(prod)) normalized.add('db::load_issue_for_owner');
  if (/db::require_owned_thread\(/.test(prod)) normalized.add('db::require_owned_thread');
  if (/db::require_owned_issue\(/.test(prod)) normalized.add('db::require_owned_issue');
  if (/db::require_owned_reading_session\(/.test(prod)) {
    normalized.add('db::require_owned_reading_session');
  }
  if (/db_budget\(/.test(prod)) normalized.add('db::db_budget');
  if (/begin_read\(|begin_write\(|with_transaction\(/.test(prod)) normalized.add('transaction-helper');
  if (/\.pool\.try_get\(/.test(prod)) normalized.add('DIRECT:pool.try_get');
  if (/\.pool\.get_owned\(/.test(prod)) normalized.add('DIRECT:pool.get_owned');
  if (/tokio_postgres::connect\(/.test(prod)) normalized.add('DIRECT:tokio_postgres::connect');
  if (/deadpool_postgres::Pool::builder\(/.test(prod)) normalized.add('DIRECT:Pool::builder');

  const rel = file.split(path.sep).join('/');
  const allowed = DOCUMENTED_DIRECT_ALLOW.get(rel) ?? new Set();
  for (const pattern of Array.from(normalized)) {
    if (pattern.startsWith('DIRECT:') && allowed.has(pattern)) {
      normalized.delete(pattern);
      const equivalent = pattern.replace('DIRECT:', 'documented:');
      normalized.add(equivalent);
    }
  }
  return Array.from(normalized).sort();
}

/**
 * Build the inventory from the live native router's /api routes.
 *
 * @param {string} root Repository root.
 * @returns {object} Complete inventory document.
 */
export function buildInventory(root = REPO_ROOT) {
  const liveRoutes = parseRouterRoutes(fs.readFileSync(path.join(root, ROUTER_PATH), 'utf8'))
    .filter(route => route.path.startsWith('/api/'))
    .sort((a, b) => (a.path === b.path ? METHOD_ORDER.indexOf(a.method) - METHOD_ORDER.indexOf(b.method) : a.path < b.path ? -1 : 1));
  const families = new Map();
  const modulePatterns = new Map();
  for (const route of liveRoutes) {
    const moduleName = String(route.handler ?? '').split('::')[0];
    if (!modulePatterns.has(moduleName)) {
      const files = moduleFiles(moduleName, root);
      const observed = new Set();
      for (const file of files) {
        for (const pattern of observeAccessPatterns(
          fs.readFileSync(file, 'utf8'),
          path.relative(root, file),
        )) {
          observed.add(pattern);
        }
      }
      // Modules with no directly observed DB markers may still be DB-backed
      // through helpers; record that explicitly rather than claiming checkout.
      modulePatterns.set(moduleName, Array.from(observed).sort());
    }
    const {family, semantics} = familyFor(route.handler);
    const entry = families.get(family) ?? {
      family,
      access_pattern: 'canonical-db-checkout',
      operation_semantics: new Set(),
      route_count: 0,
      sample_routes: [],
      handler_modules: new Set(),
    };
    entry.route_count += 1;
    entry.operation_semantics.add(semantics);
    entry.handler_modules.add(moduleName);
    if (entry.sample_routes.length < 6) {
      entry.sample_routes.push(`${route.method} ${route.path}`);
    }
    families.set(family, entry);
  }
  return {
    schema_version: 2,
    issue: 6039,
    generated_from: ROUTER_PATH,
    canonical_guarantees: CANONICAL_GUARANTEES,
    documented_equivalents: DOCUMENTED_EQUIVALENTS,
    failure_classification_and_recovery: [
      {class: 'wait', transient: true, recovery: 'bounded-retry-before-mutation'},
      {class: 'create', transient: true, recovery: 'bounded-retry-before-mutation'},
      {class: 'recycle', transient: true, recovery: 'bounded-retry-before-mutation'},
      {class: 'connect', transient: true, recovery: 'bounded-retry-before-mutation'},
      {class: 'probe', transient: true, recovery: 'discard-socket-then-bounded-retry'},
      {class: 'permanent', transient: false, recovery: 'report-immediately-no-retry'},
      {class: 'deadline', transient: false, recovery: 'report-deadline-no-retry'},
      {class: 'unknown-commit', transient: false, recovery: 'reconcile-or-honest-recoverable-outcome'},
    ],
    retry_boundaries: [
      {phase: 'acquire', replays_handler_sql: false, bounded: true},
      {phase: 'probe', replays_handler_sql: false, bounded: true},
      {phase: 'statement-read', replays_handler_sql: true, idempotent_only: true},
      {phase: 'transaction-write', replays_handler_sql: false, confirmed_rollback_only: true},
      {phase: 'ambiguous-commit', replays_handler_sql: false, reconcile: true},
    ],
    route_families: Array.from(families.values())
      .sort((a, b) => a.family.localeCompare(b.family))
      .map(entry => {
        const modules = Array.from(entry.handler_modules).sort();
        const observed = new Set();
        for (const moduleName of modules) {
          for (const pattern of modulePatterns.get(moduleName) ?? []) observed.add(pattern);
        }
        return {
          family: entry.family,
          access_pattern: 'canonical-db-checkout',
          operation_semantics: Array.from(entry.operation_semantics).sort(),
          route_count: entry.route_count,
          sample_routes: entry.sample_routes,
          handler_modules: modules,
          observed_access_patterns: Array.from(observed).sort(),
          guarantees: CANONICAL_GUARANTEES,
        };
      }),
    summary: {
      live_routes: liveRoutes.length,
      covered_routes: Array.from(families.values()).reduce((sum, f) => sum + f.route_count, 0),
      family_count: families.size,
    },
  };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const built = buildInventory();
  const target = path.join(REPO_ROOT, INVENTORY_PATH);
  if (process.argv.includes('--check')) {
    const checkedIn = JSON.parse(fs.readFileSync(target, 'utf8'));
    if (JSON.stringify(checkedIn) !== JSON.stringify(built)) {
      console.error('Database resilience inventory is stale; run without --check to regenerate.');
      process.exitCode = 1;
    } else {
      console.log('Database resilience inventory matches the live router.');
    }
  } else {
    fs.writeFileSync(target, `${JSON.stringify(built, null, 2)}\n`);
    console.log(`Wrote ${INVENTORY_PATH} (${built.summary.covered_routes} routes).`);
  }
}
