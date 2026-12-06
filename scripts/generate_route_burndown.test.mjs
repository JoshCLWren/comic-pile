import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {
  copyFileSync,
  cpSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  existsSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

import {pythonJsonDumps} from './generate_route_burndown.mjs';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const nodeScript = path.join(repoRoot, 'scripts', 'generate_route_burndown.mjs');
const fixturesRoot = path.join(repoRoot, 'scripts', '__fixtures__', 'route-burndown');
const fixtureInputs = path.join(fixturesRoot, 'inputs');
const fixtureGolden = path.join(fixturesRoot, 'golden');

const GOLDEN_BY_KEY = {
  inventory: 'inventory.json',
  vercel: 'vercel.json',
  agents: 'AGENTS.md',
  rewrite: 'vercel-rewrites.json',
};

/**
 * Stage the checked-in hermetic fixture inputs into a temp working directory.
 *
 * The generator reads `docs/api/sql-budget-sources.json` relative to cwd, so
 * the staged layout must include that path. Nothing here reads the live
 * `vercel.json`, inventory, AGENTS.md, or route fragments: fragment-only route
 * PRs intentionally leave those bot-owned artifacts stale until post-merge
 * regeneration, so comparing against them would fail every such PR in the
 * `factory-pr-auth` job (which does not regenerate before running these tests).
 *
 * @param {string} tmp Temp directory root.
 * @returns {object} Paths to the staged input/output files and fragments dir.
 */
function stageInputs(tmp) {
  const fragments = path.join(tmp, 'fragments');
  mkdirSync(path.join(tmp, 'docs', 'api'), {recursive: true});
  cpSync(path.join(fixtureInputs, 'fragments'), fragments, {recursive: true});
  for (const file of Object.values(GOLDEN_BY_KEY)) {
    copyFileSync(path.join(fixtureInputs, file), path.join(tmp, file));
  }
  copyFileSync(
    path.join(fixtureInputs, 'sql-budget-sources.json'),
    path.join(tmp, 'docs', 'api', 'sql-budget-sources.json'),
  );
  return {
    inventory: path.join(tmp, 'inventory.json'),
    vercel: path.join(tmp, 'vercel.json'),
    agents: path.join(tmp, 'AGENTS.md'),
    rewrite: path.join(tmp, 'vercel-rewrites.json'),
    fragments,
  };
}

function generatorArgs(files) {
  return [
    '--inventory', files.inventory,
    '--fragments', files.fragments,
    '--rewrite-fragment', files.rewrite,
    '--vercel', files.vercel,
    '--agents', files.agents,
  ];
}

function run(scriptCmd, args, cwd) {
  execFileSync(scriptCmd[0], [...scriptCmd.slice(1), ...args], {cwd, encoding: 'utf8'});
}

function readBytes(filePath) {
  return readFileSync(filePath);
}

/**
 * Stage the live route sources and current artifacts into a temp directory.
 *
 * Bot-owned artifacts are stale between regenerations, so tests that need a
 * fresh generation copy the live inputs instead of reading the checked-in
 * outputs.
 *
 * @param {string} tmp Temp directory root.
 * @returns {object} Paths to the staged input/output files and fragments dir.
 */
function stageLiveInputs(tmp) {
  mkdirSync(path.join(tmp, 'docs', 'api'), {recursive: true});
  cpSync(path.join(repoRoot, 'docs/api/route-fragments'), path.join(tmp, 'fragments'), {recursive: true});
  for (const [source, target] of [
    ['docs/api/v2-route-inventory.json', 'inventory.json'],
    ['docs/api/route-fragments/vercel-rewrites.json', 'vercel-rewrites.json'],
    ['vercel.json', 'vercel.json'],
    ['AGENTS.md', 'AGENTS.md'],
    ['docs/api/sql-budget-sources.json', 'docs/api/sql-budget-sources.json'],
  ]) {
    copyFileSync(path.join(repoRoot, source), path.join(tmp, target));
  }
  return {
    inventory: path.join(tmp, 'inventory.json'),
    vercel: path.join(tmp, 'vercel.json'),
    agents: path.join(tmp, 'AGENTS.md'),
    rewrite: path.join(tmp, 'vercel-rewrites.json'),
    fragments: path.join(tmp, 'fragments'),
  };
}

test('pythonJsonDumps escapes non-ASCII like Python ensure_ascii=True', () => {
  const text = pythonJsonDumps({s: 'café 😀'});
  assert.ok(text.includes('\\u00e9'), `expected \\u00e9 in ${text}`);
  assert.ok(text.includes('\\ud83d\\ude00'), `expected surrogate pair in ${text}`);
  assert.ok(!text.includes('é'), 'non-ASCII char must be escaped');
  assert.ok(!text.includes('😀'), 'astral char must be escaped');
});

test('node generator matches checked-in golden fixtures on hermetic inputs', (t) => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'route-burndown-golden-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));

  const files = stageInputs(tmp);
  run([process.execPath, nodeScript], generatorArgs(files), tmp);

  for (const [key, golden] of Object.entries(GOLDEN_BY_KEY)) {
    assert.deepEqual(
      readBytes(files[key]),
      readBytes(path.join(fixtureGolden, golden)),
      `${golden} differs from the checked-in golden fixture`,
    );
  }

  // Staleness detection is exercised against fixtures too: a freshly generated
  // tree passes --check, and mutating one output makes it fail with exit 1.
  const checkArgs = [...generatorArgs(files), '--check'];
  run([process.execPath, nodeScript], checkArgs, tmp);
  writeFileSync(files.inventory, `${readFileSync(files.inventory, 'utf8')}\n`);
  assert.throws(() => run([process.execPath, nodeScript], checkArgs, tmp), err => err.status === 1);
});


test('a stale native_roll manifest regenerates the canonical golden artifacts', (t) => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'route-burndown-stale-ingress-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));

  const files = stageInputs(tmp);
  const config = JSON.parse(readFileSync(files.vercel, 'utf8'));
  assert.ok(JSON.stringify(config).includes('native_api.rs'), 'fixture must use canonical ingress');
  // A stale generated artifact records the retired entrypoint in both its
  // build source and route destinations.
  config.builds = [
    {src: 'api/native_api.rs', use: '@vercel/rust'},
    {src: 'package.json', use: '@vercel/static-build'},
  ];
  writeFileSync(
    files.vercel,
    JSON.stringify(config, null, 2).replaceAll('native_api.rs', 'native_roll.rs'),
  );
  run([process.execPath, nodeScript], generatorArgs(files), tmp);

  for (const [key, golden] of Object.entries(GOLDEN_BY_KEY)) {
    assert.deepEqual(
      readBytes(files[key]),
      readBytes(path.join(fixtureGolden, golden)),
      `${golden} differs after regenerating a stale ingress artifact`,
    );
  }
  const checkArgs = [...generatorArgs(files), '--check'];
  run([process.execPath, nodeScript], checkArgs, tmp);
});

test('a removed native_roll fragment destination is rejected', (t) => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'route-burndown-retired-dest-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));

  const files = stageInputs(tmp);
  const fragmentFiles = readdirSync(files.fragments)
    .filter(name => name.endsWith('.json'))
    .map(name => path.join(files.fragments, name));
  let rewritten = false;
  for (const file of fragmentFiles) {
    const text = readFileSync(file, 'utf8');
    if (!text.includes('/api/native_api.rs')) continue;
    writeFileSync(file, text.replaceAll('/api/native_api.rs', '/api/native_roll.rs'));
    rewritten = true;
  }
  assert.ok(rewritten, 'a fixture fragment must exercise the canonical destination');
  assert.throws(() => run([process.execPath, nodeScript], generatorArgs(files), tmp));
});

test('generator rejects invalid fragment input and leaves fixtures untouched', (t) => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'route-burndown-invalid-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));

  const files = stageInputs(tmp);
  writeFileSync(
    path.join(files.fragments, 'invalid.json'),
    `${JSON.stringify({
      family: 'invalid',
      owned_path_patterns: ['^/api/v2/bad$'],
      defaults: {},
      operations: [{bucket: 'operations', method: 'GET', path: '/api/v2/bad', dest: '/api/bad'}],
    }, null, 2)}\n`,
  );

  assert.throws(
    () => run([process.execPath, nodeScript], generatorArgs(files), tmp),
    err => err.status === 2,
  );
  assert.deepEqual(
    readBytes(files.inventory),
    readBytes(path.join(fixtureInputs, 'inventory.json')),
    'rejected input must not modify the staged inventory',
  );
});

/**
 * Real source-fragment regression checks. The fixture tests above prove the
 * generator is deterministic; these prove active route declarations retain
 * their intended contracts before bot-owned outputs regenerate post-merge.
 * Ported from tests/test_route_burndown.py when the Python tool was retired.
 */
function liveFragment(name) {
  return JSON.parse(readFileSync(path.join(repoRoot, 'docs/api/route-fragments', name + '.json'), 'utf8'));
}

function liveOperation(fragment, method, route) {
  const op = fragment.operations.find(item => item.method === method && item.path === route);
  assert.ok(op, 'missing ' + method + ' ' + route + ' from ' + fragment.family);
  return op;
}

test('real creator source retains all eleven native v2 browser routes', () => {
  const fragment = liveFragment('creators');
  const routes = fragment.operations.filter(op => op.path.startsWith('/api/v2/creators'));
  assert.equal(routes.length, 11);
  assert.equal(new Set(routes.map(op => op.method + ' ' + op.path)).size, 11);
  for (const op of routes) {
    assert.equal(op.bucket, 'operations', op.path);
    assert.equal(op.method, 'GET', op.path);
    assert.equal(op.dest, '/api/native_api.rs', op.path);
    assert.equal(op.runtime, 'native-rust', op.path);
    assert.equal(op.status, 'target', op.path);
    assert.equal(op.owning_issue, 4836, op.path);
  }
  for (const route of [
    '/api/v2/creators',
    '/api/v2/creators/{creator_key}',
    '/api/v2/creators/{creator_key}/series/{series_key}/issues',
  ]) {
    liveOperation(fragment, 'GET', route);
  }
  // #5958: the v1 thread-issues/creators alias is retired with the closed
  // #5706 slice; the canonical v2 creatorCredits route remains.
  assert.equal(
    liveOperation(fragment, 'GET', '/api/v2/threads/{thread_id}/creatorCredits').dest,
    '/api/native_api.rs',
  );
});

test('real custom CBL source retains native reading-list route ownership', () => {
  const fragment = liveFragment('custom-cbl');
  assert.equal(fragment.operations.length, 15);
  assert.deepEqual(new Set(fragment.operations.map(op => op.bucket)), new Set(['operations']));
  assert.ok(!fragment.operations.some(op => op.method === 'OPTIONS'));
  for (const op of fragment.operations) {
    assert.equal(op.dest, '/api/native_api.rs', op.path);
    assert.equal(op.runtime, 'native-rust', op.path);
    assert.ok([4684, 4844, 5435].includes(op.owning_issue), op.path + ' owning_issue=' + op.owning_issue);
  }
  for (const [method, route, owningIssue] of [
    ['GET', '/api/v2/reading-lists', 4684],
    ['POST', '/api/v2/reading-lists', 4684],
    ['POST', '/api/v2/reading-lists/memberships:check', 5435],
    ['GET', '/api/v2/reading-lists/{list_id}', 4684],
    ['PUT', '/api/v2/reading-lists/{list_id}', 4684],
    ['DELETE', '/api/v2/reading-lists/{list_id}', 4684],
    ['GET', '/api/v2/reading-lists/{list_id}/reader', 4684],
    ['GET', '/api/v2/reading-lists/issue-candidates', 4844],
    ['GET', '/api/v2/reading-lists/{list_id}/export', 4844],
    ['POST', '/api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/applications', 4844],
    ['GET', '/api/v2/reading-lists/{list_id}/overlap-decisions', 4844],
    ['PUT', '/api/v2/reading-lists/{list_id}/overlap-decisions', 4844],
    ['DELETE', '/api/v2/reading-lists/{list_id}/overlap-decisions/{decision_id}', 4844],
  ]) {
    const op = liveOperation(fragment, method, route);
    assert.equal(op.owning_issue, owningIssue, route);
  }
  for (const [method, route] of [
    ['POST', '/api/v2/reading-lists/{list_id}/adoption-commits'],
    ['POST', '/api/v2/reading-lists/{list_id}/reading-plans/{plan_id}/adoption-commits'],
  ]) {
    const op = liveOperation(fragment, method, route);
    assert.equal(op.owning_issue, 4844, route);
  }
});

test('real taste and bug-report fragments cannot regress to Python ingress', () => {
  const taste = liveFragment('taste-discoveries');
  assert.equal(taste.operations.length, 4);
  liveOperation(taste, 'GET', '/api/v1/taste/discoveries');
  liveOperation(taste, 'POST', '/api/v1/taste/discoveries/{signal_id}/dismiss');
  for (const [method, route] of [
    ['GET', '/api/v2/users/me/tasteDiscoveries'],
    ['POST', '/api/v2/users/me/tasteDiscoveries/{id}:dismiss'],
  ]) {
    const op = liveOperation(taste, method, route);
    assert.equal(op.runtime, 'native-rust', route);
    assert.equal(op.status, 'target', route);
    assert.equal(op.owning_issue, 5717, route);
  }
  assert.ok(!taste.operations.some(op => op.method === 'OPTIONS'));
  assert.equal(taste.defaults.runtime, 'native-rust');
  for (const op of taste.operations) assert.equal(op.dest, '/api/native_api.rs', op.path);

  const bugs = liveFragment('bug-reports');
  assert.deepEqual(
    new Set(bugs.operations.map(op => op.method + ' ' + op.path)),
    new Set([
      'POST /api/bug-reports/',
      'POST /api/v1/bug-reports/',
      'POST /api/v2/bugReports',
    ]),
  );
  for (const op of bugs.operations) {
    assert.equal(op.dest, '/api/native_api.rs', op.path);
  }
  // Retained same-path aliases stay excluded from the live inventory until
  // production proof allows their retirement (#5718). The canonical v2 Create
  // is an inventoried native-rust target.
  for (const op of bugs.operations.filter(op => op.path !== '/api/v2/bugReports')) {
    assert.equal(op.exclude_from_inventory, true, op.path);
    assert.equal(op.owning_issue, 4852, op.path);
  }
  const v2 = liveOperation(bugs, 'POST', '/api/v2/bugReports');
  assert.equal(v2.runtime, 'native-rust');
  assert.equal(v2.status, 'target');
  assert.equal(v2.owning_issue, 5718);
});

test('real session and undo fragments retain native-only supported operations', () => {
  const sessions = liveFragment('sessions');
  const undo = liveFragment('undo');

  // The whole session family is the canonical AIP-122 lowerCamelCase
  // collection (#5708): List/Get/Create plus the details and snapshots reads.
  // Legacy v1/unversioned session reads remain retired (#4343, #4839). Undo
  // snapshots/restore are served on the native v2 surface.
  const expectedSessions = [
    ['GET', '/api/v2/readingSessions'],
    ['POST', '/api/v2/readingSessions'],
    ['GET', '/api/v2/readingSessions/{session_id}'],
    ['GET', '/api/v2/readingSessions/{session_id}/details'],
    ['GET', '/api/v2/readingSessions/{session_id}/snapshots'],
  ];
  const undoExpected = [
    ['GET', '/api/v2/undo/{session_id}/snapshots'],
    ['POST', '/api/v2/undo/{session_id}/snapshots/{snapshot_id}/restore'],
  ];

  assert.equal(sessions.operations.length, expectedSessions.length);
  for (const [method, route] of expectedSessions) {
    const op = liveOperation(sessions, method, route);
    assert.equal(op.dest, '/api/native_api.rs', route);
    assert.equal(op.bucket, 'operations', route);
    const expectedConsumer = method === 'POST'
      ? 'frontend/src/services/rollBootstrapApi.ts'
      : 'frontend/src/services/api-sessions.ts';
    assert.ok(op.consumers.includes(expectedConsumer), route);
  }

  assert.equal(undo.operations.length, undoExpected.length);
  for (const [method, route] of undoExpected) {
    const op = liveOperation(undo, method, route);
    assert.equal(op.bucket, 'operations', route);
    assert.equal(op.dest, '/api/native_api.rs', route);
    assert.equal(op.runtime, 'native-rust', route);
    assert.equal(op.owning_issue, 4839, route);
  }

  assert.ok(![...sessions.operations, ...undo.operations].some(
    op => op.path.includes('current-session') || op.path.includes('restore-session-start'),
  ));
  assert.ok(!sessions.operations.some(
    op => op.path.startsWith('/api/v1/sessions') || op.path.startsWith('/api/sessions'),
  ));
});

test('real releases and dependency fragments retain only canonical v2 browser routes', () => {
  const releases = liveFragment('releases');
  // #5958 retired the four release-writer v1 aliases; the v2 list is the only
  // live release surface in the source fragment.
  const expectedReleases = [
    ['GET', '/api/v2/releases'],
  ];
  assert.equal(releases.operations.length, expectedReleases.length);
  for (const [method, route] of expectedReleases) {
    const op = liveOperation(releases, method, route);
    assert.equal(op.dest, '/api/native_api.rs', route);
    if (route === '/api/v2/releases') {
      assert.equal(op.bucket, 'operations', route);
      assert.ok(op.consumers.includes('frontend/src/services/api-releases.ts'), route);
    } else {
      assert.equal(op.exclude_from_inventory, true, route);
    }
  }
  const dependencies = liveFragment('dependencies');
  assert.deepEqual(new Set(dependencies.operations.map(op => op.bucket)), new Set(['operations', 'v1_operations']));
  for (const [method, route] of [
    ['POST', '/api/v2/dependencies/'],
    ['DELETE', '/api/v2/dependencies/{dependency_id}'],
  ]) {
    const op = liveOperation(dependencies, method, route);
    assert.equal(op.dest, '/api/native_api.rs', route);
    assert.equal(op.runtime, 'native-rust', route);
  }
});

// The native contract is a build output (not committed). CI generates it in
// `rust-ingress` and sets COMICPILE_REQUIRE_GENERATED=1 so absence fails there.
const nativeContractPath = path.join(repoRoot, 'native/contracts/v2-runtime.openapi.json');
const nativeContractSkip = !existsSync(nativeContractPath) && process.env.COMICPILE_REQUIRE_GENERATED !== '1'
  ? 'native/contracts/v2-runtime.openapi.json not generated; run node scripts/generate_api_artifacts.mjs --contracts'
  : false;

test('retired identity-inbox family is absent from source fragments', () => {
  const fragmentsDir = path.join(repoRoot, 'docs/api/route-fragments');
  for (const file of readdirSync(fragmentsDir)) {
    // vercel-rewrites.json is a bot-owned generated artifact; it drops the
    // retired family only in the post-merge regeneration pass.
    if (!file.endsWith('.json') || file === 'vercel-rewrites.json') continue;
    const fragment = JSON.parse(readFileSync(path.join(fragmentsDir, file), 'utf8'));
    assert.notEqual(fragment.family, 'identity-inbox', file);
    for (const op of fragment.operations ?? []) {
      assert.equal(op.path.includes('identity-inbox'), false, `${file}: ${op.path}`);
    }
  }
});

test('retired identity-inbox operations are absent from the native contract', {skip: nativeContractSkip}, () => {
  const native = JSON.parse(readFileSync(
    path.join(repoRoot, 'native/contracts/v2-runtime.openapi.json'), 'utf8',
  ));
  const retired = Object.keys(native.paths ?? {}).filter(p => p.includes('/api/v2/identity-inbox'));
  assert.deepEqual(retired, [], 'retired identity-inbox operations must not be in the native contract');
});

test('retired roll override is a tombstone that regeneration drops from the inventory', (t) => {
  // A retired operation is removed from the fragment's operations array, but its
  // owned_path_patterns entry must stay: _mergeRouteFragments filters prior
  // inventory rows solely by those patterns (#4341 factory review finding F1).
  // Fragment-only PRs leave the bot-owned inventory stale until post-merge
  // regeneration, so stage the live inputs in a temp dir and regenerate there.
  const roll = liveFragment('roll');
  assert.ok(
    roll.owned_path_patterns.includes('^/api/v2/roll/override$'),
    'roll fragment must retain the retired override tombstone pattern',
  );
  assert.ok(
    !roll.operations.some(op => op.path === '/api/v2/roll/override'),
    'roll fragment must not re-declare the retired override operation',
  );

  const tmp = mkdtempSync(path.join(os.tmpdir(), 'route-burndown-retired-override-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));
  mkdirSync(path.join(tmp, 'docs', 'api'), {recursive: true});
  cpSync(path.join(repoRoot, 'docs/api/route-fragments'), path.join(tmp, 'fragments'), {recursive: true});
  for (const [source, target] of [
    ['docs/api/v2-route-inventory.json', 'inventory.json'],
    ['docs/api/route-fragments/vercel-rewrites.json', 'vercel-rewrites.json'],
    ['vercel.json', 'vercel.json'],
    ['AGENTS.md', 'AGENTS.md'],
    ['docs/api/sql-budget-sources.json', 'docs/api/sql-budget-sources.json'],
  ]) {
    copyFileSync(path.join(repoRoot, source), path.join(tmp, target));
  }
  const files = {
    inventory: path.join(tmp, 'inventory.json'),
    vercel: path.join(tmp, 'vercel.json'),
    agents: path.join(tmp, 'AGENTS.md'),
    rewrite: path.join(tmp, 'vercel-rewrites.json'),
    fragments: path.join(tmp, 'fragments'),
  };
  run([process.execPath, nodeScript], generatorArgs(files), tmp);

  const regenerated = JSON.parse(readFileSync(files.inventory, 'utf8'));
  const retired = op => op.method === 'POST' && op.path === '/api/v2/roll/override';
  assert.ok(!regenerated.operations.some(retired), 'regenerated inventory still lists POST /api/v2/roll/override');
  for (const bucket of ['v1_operations', 'unversioned_operations']) {
    assert.ok(!(regenerated.full_surface?.[bucket] ?? []).some(retired), bucket + ' still lists the retired route');
  }
});

test('the regenerated AGENTS.md block fits the agent-context byte and line budgets', (t) => {
  // The checked-in route artifacts are bot-owned and stale between
  // regenerations, so measure a fresh generation from live sources in a temp
  // tree. Both caps matter: the operation list grows with every new route or
  // cutover owner, and exceeding either one fails the required docs job.
  const tmp = mkdtempSync(path.join(os.tmpdir(), 'route-burndown-agents-budget-'));
  t.after(() => rmSync(tmp, {recursive: true, force: true}));
  mkdirSync(path.join(tmp, 'docs', 'api'), {recursive: true});
  cpSync(path.join(repoRoot, 'docs/api/route-fragments'), path.join(tmp, 'fragments'), {recursive: true});
  for (const [source, target] of [
    ['docs/api/v2-route-inventory.json', 'inventory.json'],
    ['docs/api/route-fragments/vercel-rewrites.json', 'vercel-rewrites.json'],
    ['vercel.json', 'vercel.json'],
    ['AGENTS.md', 'AGENTS.md'],
    ['docs/api/sql-budget-sources.json', 'docs/api/sql-budget-sources.json'],
  ]) {
    copyFileSync(path.join(repoRoot, source), path.join(tmp, target));
  }
  const files = {
    inventory: path.join(tmp, 'inventory.json'),
    vercel: path.join(tmp, 'vercel.json'),
    agents: path.join(tmp, 'AGENTS.md'),
    rewrite: path.join(tmp, 'vercel-rewrites.json'),
    fragments: path.join(tmp, 'fragments'),
  };
  run([process.execPath, nodeScript], generatorArgs(files), tmp);

  const budget = JSON.parse(readFileSync(path.join(repoRoot, 'scripts', 'agent_context_budget.json'), 'utf8'));
  const entry = budget.files['AGENTS.md'];
  const text = readFileSync(files.agents, 'utf8');
  const bytes = Buffer.byteLength(text, 'utf8');
  const lines = text.split('\n').length - (text.endsWith('\n') ? 1 : 0);
  assert.ok(bytes <= entry.max_bytes, `AGENTS.md is ${bytes} bytes; budget is ${entry.max_bytes}`);
  assert.ok(lines <= entry.max_lines, `AGENTS.md is ${lines} lines; budget is ${entry.max_lines}`);
});
