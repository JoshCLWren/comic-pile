import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';
import {checkRepository, checkVercelConfig, EXPECTED_SPA_PRERENDER_SRC, isApiRouteSrc} from './check_static_vercel_routing.mjs';
import {allDerivedOperations, deriveInventory, loadCatalogueBaseline, loadFragments} from './route_inventory.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function repoConfig() {
  return JSON.parse(readFileSync(path.join(ROOT, 'vercel.json'), 'utf8'));
}

const BUCKETS = ['operations', 'v1_operations', 'unversioned_operations'];

function operationKey(bucket, operation) {
  return `${bucket} ${operation.method} ${operation.path}`;
}

/**
 * Count each catalogue operation that the source files declare, keyed by
 * bucket and METHOD path. This applies the documented source rules here, apart
 * from deriveInventory: a fragment's owned_path_patterns supersede baseline
 * rows, and exclude_from_inventory removes a fragment operation.
 */
function sourceOperationCounts(root) {
  const fragments = loadFragments(root);
  const owned = fragments.flatMap(fragment => fragment.owned_path_patterns).map(pattern => new RegExp(`^(?:${pattern})$`));
  const counts = new Map();
  const add = key => counts.set(key, (counts.get(key) ?? 0) + 1);
  const baseline = loadCatalogueBaseline(root);
  for (const bucket of BUCKETS) {
    for (const operation of baseline[bucket]) {
      if (!owned.some(pattern => pattern.test(String(operation.path ?? '')))) add(operationKey(bucket, operation));
    }
  }
  for (const fragment of fragments) {
    for (const operation of fragment.operations) {
      if (operation?.exclude_from_inventory) continue;
      add(operationKey(BUCKETS.includes(operation.bucket) ? operation.bucket : 'operations', operation));
    }
  }
  return counts;
}

test('repository vercel.json keeps exactly one API catch-all and one Rust function', () => {
  const {config, operations, failures} = checkRepository(ROOT);
  assert.deepEqual(failures, []);
  const apiRoutes = config.routes.filter(route => isApiRouteSrc(route.src));
  assert.equal(apiRoutes.length, 1);
  assert.equal(apiRoutes[0].src, '/api(?:/.*)?');
  assert.equal(apiRoutes[0].dest, '/api/native_api.rs');
  assert.equal(config.builds.filter(build => build.use === '@vercel/rust').length, 1);
  const checked = operations.map(operation => `${operation.method} ${operation.path}`).sort();
  const derived = allDerivedOperations(ROOT).map(operation => `${operation.method} ${operation.path}`).sort();
  assert.deepEqual(checked, derived, 'the routing check must see every derived catalogue operation');
});

test('every removed explicit route surface still resolves through the catch-all', () => {
  // The 16 explicit rewrites deleted in #6752, expanded with representative
  // catalogued operations: each concrete METHOD path must match the catch-all
  // regardless of method, exactly as the explicit method-restricted rewrites
  // plus the catch-all behaved before.
  const probes = [
    ['GET', '/api/v2/health'],
    ['GET', '/api/v2/roll/bootstrap'],
    ['POST', '/api/v2/reading-sessions'],
    ['POST', '/api/v2/roll/dice-command'],
    ['POST', '/api/v2/roll/offer'],
    ['POST', '/api/v2/roll/reset'],
    ['GET', '/api/v2/roll/die-state'],
    ['GET', '/api/v2/roll/eligible-issue-ids'],
    ['POST', '/api/v2/reading-boundaries'],
    ['GET', '/api/v2/queue-entries/1'],
    ['PATCH', '/api/v2/queue-entries/1'],
    ['POST', '/api/v2/queue-orders'],
    ['GET', '/api/v2/reading-graph'],
    ['GET', '/api/v2/continuity-plans/1/reader'],
    ['POST', '/api/v2/continuity-plans/1/recovery'],
    ['POST', '/api/v2/reading-graph/repairs'],
    ['GET', '/api/v2/_unknown-route-probe'],
    ['DELETE', '/api/v2/anything/else'],
  ];
  const catchAll = new RegExp('^(?:/api(?:/.*)?)$');
  for (const [method, probe] of probes) {
    assert.ok(catchAll.test(probe), `${method} ${probe} must reach the Rust catch-all`);
  }
  assert.ok(!catchAll.test('/login'));
  assert.ok(!catchAll.test('/assets/index.js'));
});

test('an explicit API rewrite, second Rust build, or method restriction fails closed', () => {
  const operations = [{method: 'GET', path: '/api/v2/health'}];
  const explicit = repoConfig();
  explicit.routes.splice(0, 0, {src: '/api/v2/health', methods: ['GET'], dest: '/api/native_api.rs'});
  assert.ok(checkVercelConfig(explicit, operations).some(message => message.includes('exactly one API route')));

  const secondBuild = repoConfig();
  secondBuild.builds.push({src: 'api/other.rs', use: '@vercel/rust'});
  assert.ok(checkVercelConfig(secondBuild, operations).some(message => message.includes('@vercel/rust')));

  const restricted = repoConfig();
  restricted.routes.find(route => route.src === '/api(?:/.*)?').methods = ['GET'];
  assert.ok(checkVercelConfig(restricted, operations).some(message => message.includes('must not restrict methods')));

  const wrongDest = repoConfig();
  wrongDest.routes.find(route => route.src === '/api(?:/.*)?').dest = '/api/other.rs';
  assert.ok(checkVercelConfig(wrongDest, operations).some(message => message.includes('must target /api/native_api.rs')));
});

test('SPA prerender enumeration must match the frontend route declarations', () => {
  const operations = [{method: 'GET', path: '/api/v2/health'}];
  const drifted = repoConfig();
  const prerender = drifted.routes.find(route => route.dest === '/$1.html');
  assert.ok(prerender, 'repository vercel.json keeps the SPA prerender route');
  assert.equal(prerender.src, EXPECTED_SPA_PRERENDER_SRC);

  prerender.src = '/(login|queue)(\\.html)?';
  const failures = checkVercelConfig(drifted, operations);
  const drift = failures.find(message => message.includes('SPA prerender route src drifted'));
  assert.ok(drift, `expected a drift failure, got: ${failures.join('; ')}`);
  assert.ok(
    drift.includes(EXPECTED_SPA_PRERENDER_SRC),
    'the failure must print the exact expected src so the hand edit is a copy-paste',
  );
  assert.ok(drift.includes('/(login|queue)(\\.html)?'));

  const missing = repoConfig();
  missing.routes = missing.routes.filter(route => route.dest !== '/$1.html');
  assert.ok(checkVercelConfig(missing, operations).some(message => message.includes('exactly one SPA prerender route')));
});

test('derived catalogue holds each source operation exactly once', () => {
  const counts = sourceOperationCounts(ROOT);
  const repeated = [...counts].flatMap(([key, count]) => (count !== 1 ? [key] : []));
  assert.deepEqual(repeated, [], 'each source operation must be declared exactly once');
  const derivedKeys = allDerivedOperations(ROOT).map(operation => operationKey(operation.bucket, operation));
  assert.ok(derivedKeys.length > 0, 'the derived catalogue must not be empty');
  assert.equal(new Set(derivedKeys).size, derivedKeys.length, 'the derived catalogue must not repeat an operation');
  assert.deepEqual([...derivedKeys].sort(), [...counts.keys()].sort());
});

test('derived catalogue keeps the relationship route and retired records', () => {
  const inventory = deriveInventory(ROOT);
  const relationships = inventory.operations.filter(
    operation => operation.path === '/api/v2/cblSources/{source_id}/readingListRelationships',
  );
  assert.deepEqual(relationships.map(({method, runtime, owning_issue}) => [method, runtime, owning_issue]), [
    ['GET', 'native-rust', 6946],
  ]);
  assert.equal(inventory.v1_operations.length, 0); // #6766: residual v1 reading-order-groups baseline rows retired with the Rust-only export
  assert.equal(inventory.unversioned_operations.length, 0);
  assert.equal(inventory.retired_legacy_operations.length, 6);
  const keys = inventory.operations.map(operation => `${operation.method} ${operation.path}`);
  assert.equal(new Set(keys).size, keys.length);
});
