import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';
import {checkRepository, checkVercelConfig, EXPECTED_SPA_PRERENDER_SRC, isApiRouteSrc} from './check_static_vercel_routing.mjs';
import {deriveInventory} from './route_inventory.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function repoConfig() {
  return JSON.parse(readFileSync(path.join(ROOT, 'vercel.json'), 'utf8'));
}

test('repository vercel.json keeps exactly one API catch-all and one Rust function', () => {
  const {config, operations, failures} = checkRepository(ROOT);
  assert.deepEqual(failures, []);
  const apiRoutes = config.routes.filter(route => isApiRouteSrc(route.src));
  assert.equal(apiRoutes.length, 1);
  assert.equal(apiRoutes[0].src, '/api(?:/.*)?');
  assert.equal(apiRoutes[0].dest, '/api/native_api.rs');
  assert.equal(config.builds.filter(build => build.use === '@vercel/rust').length, 1);
  // #5886 retired the five read-only session/snapshot reads and three stale
  // kebab-case reading-session catalogue records, #4340 retired
  // POST /api/v2/roll/dismiss-pending, #3678 retired the 19 Reading Plan operations,
  // #6863 added ambientCovers, #3230 added the sessionless undo restore, and #7001 retired
  // the 4 issue-duplicate-reconciliation operations.
  assert.ok(operations.length >= 189, 'derived catalogue covers every surviving v2 operation plus retained v1');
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

test('derived catalogue preserves the pre-change operation counts and retired records', () => {
  const inventory = deriveInventory(ROOT);
  // +1: PUT /api/v2/issues/{issue_id}/on-sale-date (#6656); -2: GET /api/v2/roll/bootstrap
  // and POST /api/v2/readingSessions retired (#4299); -1: POST /api/v2/roll/dismiss-pending (#4340);
  // -8: the five read-only session/snapshot reads and three stale kebab-case
  // reading-session records retired (#5886); +2: queue-exclusions stopReadingSeries and
  // resumeReadingSeries (#6744); +1: GET /api/v2/reading-lists/{list_id}/sharedDefinition (#6943);
  // +4: Reading List abandonment operations (#6745); -19: the Reading Plan operations retired (#3678);
  // +1: GET /api/v2/ambientCovers (#6863);
  // +1: POST /api/v2/undo/snapshots/{snapshot_id}/restore (#3230 sessionless correction);
  // -1: POST /api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore deleted (#3230);
  // -4: the issue-duplicate-reconciliation operations retired (#7001);
  // +1: caller's existing Reading Lists related to a CBL source (#6946);
  // +1: GET /api/v2/issues/{issue_id}/affinity (#7023);
  // +1: GET /api/v2/readerManifest (#7262).
  assert.equal(inventory.operations.length, 189);
  const relationships = inventory.operations.filter(
    operation => operation.path === '/api/v2/cblSources/{source_id}/readingListRelationships',
  );
  assert.deepEqual(relationships.map(({method, runtime, owning_issue}) => [method, runtime, owning_issue]), [
    ['GET', 'native-rust', 6946],
  ]);
  assert.equal(inventory.v1_operations.length, 7); // -1: retired v1 project-preview baseline row removed (#3678)
  assert.equal(inventory.unversioned_operations.length, 0);
  assert.equal(inventory.retired_legacy_operations.length, 6);
  const keys = inventory.operations.map(operation => `${operation.method} ${operation.path}`);
  assert.equal(new Set(keys).size, keys.length);
});
