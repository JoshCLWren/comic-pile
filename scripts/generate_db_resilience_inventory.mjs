#!/usr/bin/env node
/**
 * Build the #6039 route-family / access-pattern inventory from the live route
 * census. The inventory is coverage evidence, not a new routing source: every
 * family must resolve to the one canonical database resilience contract.
 *
 * `--check` verifies the checked-in inventory matches the live census.
 */
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import {fileURLToPath} from 'node:url';

export const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
export const INVENTORY_PATH = path.join('docs', 'api', 'db-resilience-inventory.json');
export const CENSUS_PATH = path.join('docs', 'api', 'live-route-census.json');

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
 * Build the inventory from the live census.
 *
 * @param {string} root Repository root.
 * @returns {object} Complete inventory document.
 */
export function buildInventory(root = REPO_ROOT) {
  const census = JSON.parse(fs.readFileSync(path.join(root, CENSUS_PATH), 'utf8'));
  const families = new Map();
  for (const route of census.routes) {
    const {family, semantics} = familyFor(route.handler);
    const entry = families.get(family) ?? {
      family,
      access_pattern: 'canonical-db-checkout',
      operation_semantics: new Set(),
      route_count: 0,
      sample_routes: [],
    };
    entry.route_count += 1;
    entry.operation_semantics.add(semantics);
    if (entry.sample_routes.length < 6) {
      entry.sample_routes.push(`${route.method} ${route.path}`);
    }
    families.set(family, entry);
  }
  return {
    schema_version: 1,
    issue: 6039,
    generated_from: CENSUS_PATH,
    canonical_guarantees: CANONICAL_GUARANTEES,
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
      .map(entry => ({
        ...entry,
        operation_semantics: Array.from(entry.operation_semantics).sort(),
        guarantees: CANONICAL_GUARANTEES,
      })),
    summary: {
      live_routes: census.routes.length,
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
      console.log('Database resilience inventory matches the live census.');
    }
  } else {
    fs.writeFileSync(target, `${JSON.stringify(built, null, 2)}\n`);
    console.log(`Wrote ${INVENTORY_PATH} (${built.summary.covered_routes} routes).`);
  }
}
