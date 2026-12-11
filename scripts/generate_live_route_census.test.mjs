import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {cpSync, existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

import {
  callerMatchesRoute,
  generate,
  normalizeCallerPath,
  parseRouterRoutes,
  pathsMatch,
  RETIRED_CBL_ADOPTION_KEYS,
  RETIRED_CBL_ADOPTION_V2_REPLACEMENTS,
  RETIRED_CBL_ROUTE_KEYS,
  RETIRED_CBL_ROUTE_V2_REPLACEMENTS,
  scanCallers,
} from './generate_live_route_census.mjs';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const script = path.join(repoRoot, 'scripts', 'generate_live_route_census.mjs');
const fixturesRoot = path.join(repoRoot, 'scripts', '__fixtures__', 'live-route-census');
const inputsRoot = path.join(fixturesRoot, 'inputs');
const goldenRoot = path.join(fixturesRoot, 'golden');

/** Stage hermetic fixture inputs into a temporary repository root. */
function stage(tmp) {
  cpSync(inputsRoot, tmp, {recursive: true});
  return tmp;
}

function run(root, ...args) {
  return execFileSync(process.execPath, [script, '--root', root, ...args], {
    cwd: repoRoot,
    encoding: 'utf8',
  });
}

test('router parser records live registrations and ignores test-module strings', () => {
  const source = readFileSync(path.join(inputsRoot, 'native/roll-service/src/lib.rs'), 'utf8');
  const routes = parseRouterRoutes(source);
  assert.equal(routes.length, 5);
  const stale = routes.find(route => route.path === '/api/v1/threads/stale');
  assert.deepEqual(
    {method: stale.method, handler: stale.handler},
    {method: 'GET', handler: 'thread_lifecycle::list_stale_threads'},
  );
  assert.ok(!routes.some(route => route.path === '/api/v1/threads/7/stale'));
  const inline = routes.find(route => route.path === '/health');
  assert.equal(inline.handler, '<inline>');
  const {census} = generate(inputsRoot);
  assert.ok(!census.routes.some(route => route.path === '/health'), 'non-API routes are outside the census');
});

test('path and HTTP-method matching are independent and deterministic', () => {
  assert.equal(normalizeCallerPath('/v1/threads/${id}/stale'), '/api/v1/threads/{param}/stale');
  assert.equal(normalizeCallerPath('/api/v1/threads/stale?page=2'), '/api/v1/threads/stale');
  assert.ok(pathsMatch('/api/v1/threads/{param}/stale', '/api/v1/threads/{thread_id}/stale'));
  assert.ok(!pathsMatch('/api/v1/threads/stale', '/api/v1/threads/{thread_id}/other'));
  assert.ok(!pathsMatch('/api/v1/threads/stale/extra', '/api/v1/threads/stale'));
  const route = {method: 'GET', path: '/api/v1/threads/{thread_id}/stale'};
  assert.ok(callerMatchesRoute({method: 'GET', path: '/api/v1/threads/{param}/stale'}, route));
  assert.ok(!callerMatchesRoute({method: 'POST', path: '/api/v1/threads/{param}/stale'}, route));
  assert.ok(callerMatchesRoute({method: '', path: '/api/v1/threads/7/stale'}, route));
});

test('caller scan excludes generated, type and fixture references', () => {
  const callers = scanCallers(inputsRoot);
  const paths = callers.map(caller => caller.path);
  assert.ok(!paths.some(callerPath => callerPath.includes('retired-fixture-only')));
  assert.ok(!callers.some(caller => caller.file.startsWith('frontend/src/generated/')));
  assert.ok(callers.some(caller => caller.file === 'frontend/src/services/api-threads.ts'));
  assert.ok(callers.some(caller => caller.file === 'scripts/ops/cli.mjs'));
  assert.ok(callers.some(caller => caller.file === 'frontend/src/test/api.spec.ts'));
  assert.equal(
    callers.filter(caller => caller.drift_checked).length,
    3,
    'generated/fixture references and synthetic spec data are not drift sources',
  );
});

test('the retirement allowlist is derived in memory and never written', t => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'live-census-derived-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));
  stage(tmp);
  assert.match(run(tmp, '--check'), /Verified live route census/);
  assert.ok(!existsSync(path.join(tmp, 'docs/api/v1-retirement-allowlist.json')));
  const {allowlist} = generate(tmp);
  assert.ok(allowlist.entries.length > 0);
  assert.match(run(tmp), /nothing written/);
  assert.ok(!existsSync(path.join(tmp, 'docs/api/v1-retirement-allowlist.json')));
});

test('retired CBL compare and candidate discovery are tombstoned, not live', () => {
  const census = generate(repoRoot).census;
  const dispositions = JSON.parse(
    readFileSync(path.join(repoRoot, 'docs/api/v1-route-dispositions.json'), 'utf8'),
  );
  for (const key of RETIRED_CBL_ROUTE_KEYS) {
    // The disposition override now describes a 404 tombstone owned by #6502,
    // and the retirement itself is recorded in retired_cross_references.
    const override = dispositions.overrides[key];
    assert.ok(override, `${key} must keep a disposition override`);
    assert.equal(override.owner_issue, 6502, `${key} override must be owned by #6502`);
    assert.equal(override.rollout_status, 'pinned-404', `${key} override must be pinned to 404`);
    const crossReference = dispositions.retired_cross_references.find(
      item => `${item.method} ${item.path}` === key,
    );
    assert.ok(crossReference, `${key} must record a retirement cross-reference`);
    assert.equal(crossReference.status, 'not-live');
    assert.equal(crossReference.retired_by_issue, 6502);
    assert.equal(crossReference.disposition, RETIRED_CBL_ROUTE_V2_REPLACEMENTS.get(key));

    // Any registration that survives is a 404 tombstone owned by #6502.
    const route = census.routes.find(item => `${item.method} ${item.path}` === key);
    if (!route) continue;
    assert.equal(route.owner_issue, 6502, `${key} tombstone must be owned by #6502`);
    assert.equal(route.rollout_status, 'pinned-404', `${key} tombstone must be pinned to 404`);
    assert.equal(route.needs_owner_issue, false, `${key} tombstone must not be baseline debt`);
    assert.equal(route.disposition, RETIRED_CBL_ROUTE_V2_REPLACEMENTS.get(key));
  }
  // Neither retired operation may be reachable through a live fragment
  // declaration: the frontend only calls the canonical v2 operations.
  const fragment = JSON.parse(
    readFileSync(path.join(repoRoot, 'docs/api/route-fragments/issue-identity.json'), 'utf8'),
  );
  const fragmentPaths = new Set(fragment.operations.map(op => `${op.method} ${op.path}`));
  for (const key of RETIRED_CBL_ROUTE_KEYS) {
    assert.equal(fragmentPaths.has(key), false, `${key} must be absent from the route fragment`);
  }
  const v2Keys = ['POST /api/v2/cblSources:compare', 'GET /api/v2/reading-lists/{list_id}/cblCandidates'];
  for (const key of v2Keys) {
    assert.equal(
      fragmentPaths.has(key),
      false,
      `${key} is owned by another family fragment, not issue-identity`,
    );
  }
});

test('retired v1 CBL preview/plan routes are tombstoned, not live', () => {
  const census = generate(repoRoot).census;
  const dispositions = JSON.parse(
    readFileSync(path.join(repoRoot, 'docs/api/v1-route-dispositions.json'), 'utf8'),
  );
  const fragmentDir = path.join(repoRoot, 'docs/api/route-fragments');
  const fragmentPaths = new Set();
  for (const name of readdirSync(fragmentDir).sort()) {
    if (!name.endsWith('.json') || name === 'vercel-rewrites.json') continue;
    const fragment = JSON.parse(readFileSync(path.join(fragmentDir, name), 'utf8'));
    for (const op of fragment.operations ?? []) fragmentPaths.add(`${op.method} ${op.path}`);
  }
  for (const key of RETIRED_CBL_ADOPTION_KEYS) {
    // #6506 retired all three v1 CBL preview/plan routes: the disposition
    // override describes a 404 tombstone owned by #6506, and the retirement is
    // recorded in retired_cross_references.
    const override = dispositions.overrides[key];
    assert.ok(override, `${key} must keep a disposition override`);
    assert.equal(override.owner_issue, 6506, `${key} override must be owned by #6506`);
    assert.equal(override.rollout_status, 'pinned-404', `${key} override must be pinned to 404`);
    const crossReference = dispositions.retired_cross_references.find(
      item => `${item.method} ${item.path}` === key,
    );
    assert.ok(crossReference, `${key} must record a retirement cross-reference`);
    assert.equal(crossReference.status, 'not-live');
    assert.equal(crossReference.retired_by_issue, 6506);
    assert.equal(crossReference.disposition, RETIRED_CBL_ADOPTION_V2_REPLACEMENTS.get(key));

    // The tombstone registration survives in the inner router and is owned by
    // #6506; it must never be a live dispatch again.
    const route = census.routes.find(item => `${item.method} ${item.path}` === key);
    assert.ok(route, `${key} tombstone must stay registered in the inner router`);
    assert.equal(route.owner_issue, 6506, `${key} tombstone must be owned by #6506`);
    assert.equal(route.rollout_status, 'pinned-404', `${key} tombstone must be pinned to 404`);
    assert.equal(route.needs_owner_issue, false, `${key} tombstone must not be baseline debt`);
    assert.equal(route.disposition, RETIRED_CBL_ADOPTION_V2_REPLACEMENTS.get(key));

    // No live fragment declaration may keep the retired operation reachable.
    assert.equal(fragmentPaths.has(key), false, `${key} must be absent from every route fragment`);
  }
});

test('every current live v1 method has an owner and a disposition', () => {
  const census = generate(repoRoot).census;
  const allowlist = generate(repoRoot).allowlist;
  const v1 = census.routes.filter(route => route.version === 'v1');
  assert.ok(v1.length > 0);
  for (const route of v1) {
    assert.ok(Number.isInteger(route.owner_issue) && route.owner_issue > 0, `${route.path} has no owner`);
    assert.ok(route.disposition && route.disposition !== 'needs-owner-disposition', `${route.path} has no disposition`);
    assert.equal(route.needs_owner_issue, false, `${route.path} is unowned baseline drift`);
    assert.ok(
      allowlist.entries.some(entry => entry.method === route.method && entry.path === route.path),
      `${route.method} ${route.path} is missing from the retirement allowlist`,
    );
  }
  assert.equal(census.summary.v1_needing_owner, 0);
});

test('CI gate rejects a new first-party v1 call', t => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'live-census-new-call-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));
  stage(tmp);
  const service = path.join(tmp, 'frontend/src/services/api-threads.ts');
  writeFileSync(service, `${readFileSync(service, 'utf8')}\nclient.get('/v1/threads/never-owned')\n`);
  const failures = generate(tmp).failures;
  assert.ok(
    failures.some(failure => failure.includes('/v1/threads/never-owned')),
    `expected a new-v1-call failure, got ${JSON.stringify(failures)}`,
  );
});

test('CI gate rejects an unowned v1 route registration', t => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'live-census-unowned-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));
  stage(tmp);
  const router = path.join(tmp, 'native/roll-service/src/lib.rs');
  const source = readFileSync(router, 'utf8').replace(
    '.route("/health", get(|| async { "ok" }))',
    '.route("/health", get(|| async { "ok" }))\n        .route("/api/v1/unowned/new", post(mystery::handler))',
  );
  writeFileSync(router, source);
  const failures = generate(tmp).failures;
  assert.ok(failures.some(failure => failure.includes('/api/v1/unowned/new')), JSON.stringify(failures));
});

test('CI gate rejects unresolved ingress and stale baseline debt', t => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'live-census-ingress-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));
  stage(tmp);
  writeFileSync(path.join(tmp, 'vercel.json'), '{"routes":[]}\n');
  const dispositionsPath = path.join(tmp, 'docs/api/v1-route-dispositions.json');
  const dispositions = JSON.parse(readFileSync(dispositionsPath, 'utf8'));
  dispositions.known_unowned_baseline = ['GET /api/v1/retired'];
  writeFileSync(dispositionsPath, `${JSON.stringify(dispositions, null, 2)}\n`);
  const failures = generate(tmp).failures;
  assert.ok(failures.some(failure => failure.includes('no production ingress')), JSON.stringify(failures));
  assert.ok(failures.some(failure => failure.includes('known baseline debt')), JSON.stringify(failures));
});

test('declared stale callers owned by an open migration are not new v1 drift', t => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'live-census-stale-caller-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));
  stage(tmp);
  const callerPath = path.join(tmp, 'frontend/src/services/api-threads.ts');
  const source = readFileSync(callerPath, 'utf8');
  writeFileSync(
    callerPath,
    `${source}\nclient.post('/v1/threads/\${threadId}:migrateToIssues', {issues: []})\n`,
  );
  const drift = generate(tmp).failures.filter(failure => failure.includes('migrateToIssues'));
  assert.ok(drift.length > 0, 'an undeclared stale caller must still fail the drift gate');

  const dispositionsPath = path.join(tmp, 'docs/api/v1-route-dispositions.json');
  const dispositions = JSON.parse(readFileSync(dispositionsPath, 'utf8'));
  dispositions.known_stale_callers = [
    {
      method: 'POST',
      path: '/api/v1/threads/{param}:migrateToIssues',
      owner_issue: 5707,
    },
  ];
  writeFileSync(dispositionsPath, `${JSON.stringify(dispositions, null, 2)}\n`);
  const after = generate(tmp).failures.filter(failure => failure.includes('migrateToIssues'));
  assert.deepEqual(after, [], 'the declared stale caller must be exempt from drift');
});

test('the live repository passes the census gate', () => {
  const check = execFileSync(process.execPath, [script, '--check'], {cwd: repoRoot, encoding: 'utf8'});
  assert.match(check, /Verified live route census/);
});

