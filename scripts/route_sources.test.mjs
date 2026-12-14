import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

import {readIngressRouterSource, readInnerRouterSource, ROUTES_DIR} from './route_sources.mjs';
import {parseRegisteredRoutes} from './check_final_legacy_route_guard.mjs';

function stage(t) {
  const root = mkdtempSync(path.join(os.tmpdir(), 'route-sources-'));
  t.after(() => rmSync(root, {recursive: true, force: true}));
  mkdirSync(path.join(root, ROUTES_DIR), {recursive: true});
  mkdirSync(path.join(root, 'api'), {recursive: true});
  mkdirSync(path.join(root, 'native/roll-service/src'), {recursive: true});
  writeFileSync(path.join(root, 'native/roll-service/src/lib.rs'),
    'pub fn router(state: S) -> Router {\n    routes::mount_all(Router::new())\n        .with_state(state)\n}\n');
  writeFileSync(path.join(root, 'api/native_api.rs'),
    'fn app() -> Router {\n    let router = Router::new()\n        .route("/api/v2/health", get(native_health));\n    ingress_all(router)\n}\n');
  writeFileSync(path.join(root, ROUTES_DIR, 'widgets.rs'), [
    'pub(crate) fn mount(router: R) -> R {',
    '    router\n        .route("/api/v2/widgets", get(widgets::list).post(widgets::create))',
    '}',
    '',
    'pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router {',
    '    router\n        .route("/api/v2/widgets", get(native_dispatch.clone()).post(native_dispatch.clone()))',
    '}',
    '',
  ].join('\n'));
  writeFileSync(path.join(root, ROUTES_DIR, 'mod.rs'), 'mod widgets;\n');
  return root;
}

test('family mount chains are spliced into the inner router source', t => {
  const routes = parseRegisteredRoutes(readInnerRouterSource(stage(t)));
  assert.deepEqual(routes.map(r => `${r.method} ${r.path}`).sort(), ['GET /api/v2/widgets', 'POST /api/v2/widgets']);
});

test('family ingress chains are spliced into the ingress source and kept apart from mount', t => {
  const routes = parseRegisteredRoutes(readIngressRouterSource(stage(t)));
  assert.deepEqual(
    routes.map(r => `${r.method} ${r.path}`).sort(),
    ['GET /api/v2/health', 'GET /api/v2/widgets', 'POST /api/v2/widgets'],
  );
});

function stageTwo(t) {
  const root = stage(t);
  // A second, independent family adds only its own file; the central
  // registration file (mod.rs) is not edited for it (issue #6895).
  writeFileSync(path.join(root, ROUTES_DIR, 'gadgets.rs'), [
    'pub(crate) fn mount(router: R) -> R {',
    '    router\n        .route("/api/v2/gadgets", get(gadgets::list))',
    '}',
    '',
    'pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router {',
    '    router\n        .route("/api/v2/gadgets", get(native_dispatch.clone()))',
    '}',
    '',
  ].join('\n'));
  return root;
}

// JS-source side of the #6895 proof: the census/guard parsers splice in both
// families. The actual Rust registration proof is the build.rs test below;
// this test alone would also pass on main, where route_sources.mjs already
// scans the routes directory.
test('two independent families are both registered without editing a shared list', t => {
  const root = stageTwo(t);
  const inner = parseRegisteredRoutes(readInnerRouterSource(root));
  assert.deepEqual(
    inner.map(r => `${r.method} ${r.path}`).sort(),
    ['GET /api/v2/gadgets', 'GET /api/v2/widgets', 'POST /api/v2/widgets'],
  );
  const ingress = parseRegisteredRoutes(readIngressRouterSource(root));
  assert.deepEqual(
    ingress.map(r => `${r.method} ${r.path}`).sort(),
    ['GET /api/v2/gadgets', 'GET /api/v2/health', 'GET /api/v2/widgets', 'POST /api/v2/widgets'],
  );
});

// --- Actual registration proof (#6895): drive the real build script. ---
//
// The tests above exercise route_sources.mjs, the JS text parser used by the
// census scripts. The Rust router, however, is registered by
// native/roll-service/build.rs, which derives the generated `mod`/`mount_all`/
// `ingress_all` lists from the files present under src/routes/. This test
// compiles that exact build.rs with rustc and runs it against a scratch
// crate, so it fails if the build step ever stops scanning the routes
// directory (e.g. a hardcoded family list): a brand-new family file must
// appear in the generated registration with no edit to the central
// routes/mod.rs, and must disappear again when the family file is removed.
const BUILD_RS = path.join(
  path.dirname(fileURLToPath(import.meta.url)), '..', 'native', 'roll-service', 'build.rs',
);

function compileBuildRs(t) {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'route-build-rs-'));
  t.after(() => rmSync(dir, {recursive: true, force: true}));
  const bin = path.join(dir, process.platform === 'win32' ? 'build-script.exe' : 'build-script');
  const res = spawnSync('rustc', ['--edition', '2021', BUILD_RS, '-o', bin], {encoding: 'utf8'});
  assert.equal(res.error, undefined, `rustc is required to run build.rs: ${res.error}`);
  assert.equal(res.status, 0, `compiling ${BUILD_RS} failed:\n${res.stderr}`);
  return bin;
}

function familySource(name) {
  return [
    'pub(crate) fn mount(router: R) -> R {',
    `    router.route("/api/v2/${name}", get(${name}::list))`,
    '}',
    '',
    'pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router {',
    `    router.route("/api/v2/${name}", get(native_dispatch.clone()))`,
    '}',
    '',
  ].join('\n');
}

// A scratch crate root as build.rs sees it: src/routes/ only. The central
// src/routes/mod.rs lists just `widgets`; it is never edited for gadgets.
function stageBuildCrate(t, files) {
  const root = mkdtempSync(path.join(os.tmpdir(), 'build-rs-crate-'));
  t.after(() => rmSync(root, {recursive: true, force: true}));
  mkdirSync(path.join(root, 'src', 'routes'), {recursive: true});
  writeFileSync(path.join(root, 'src', 'routes', 'mod.rs'), 'mod widgets;\n');
  for (const [name, source] of Object.entries(files)) {
    writeFileSync(path.join(root, 'src', 'routes', name), source);
  }
  return root;
}

function runBuildRs(bin, root) {
  const outDir = path.join(root, 'out');
  mkdirSync(outDir, {recursive: true});
  const res = spawnSync(bin, [], {
    cwd: root,
    env: {...process.env, OUT_DIR: outDir},
    encoding: 'utf8',
  });
  let generated = '';
  try {
    generated = readFileSync(path.join(outDir, 'routes_generated.rs'), 'utf8');
  } catch {
    // A rejected crate writes no registration; callers assert on the exit.
  }
  return {status: res.status, stderr: res.stderr ?? '', generated};
}

test('build.rs registers a new family file without editing routes/mod.rs and drops it when removed', t => {
  const bin = compileBuildRs(t);
  const root = stageBuildCrate(t, {
    'widgets.rs': familySource('widgets'),
    'gadgets.rs': familySource('gadgets'),
  });

  let run = runBuildRs(bin, root);
  assert.equal(run.status, 0, `build.rs failed:\n${run.stderr}`);
  for (const family of ['widgets', 'gadgets']) {
    assert.match(run.generated, new RegExp(`#\\[path = "[^"]*/${family}\\.rs"\\]\\npub\\(crate\\) mod ${family};`));
    assert.match(run.generated, new RegExp(`${family}::mount\\(router\\)`));
    assert.match(run.generated, new RegExp(`${family}::ingress\\(router, native_dispatch\\.clone\\(\\)\\)`));
  }
  // The central file was never touched for the new family.
  assert.equal(readFileSync(path.join(root, 'src', 'routes', 'mod.rs'), 'utf8'), 'mod widgets;\n');

  rmSync(path.join(root, 'src', 'routes', 'gadgets.rs'));
  run = runBuildRs(bin, root);
  assert.equal(run.status, 0, `build.rs failed after removal:\n${run.stderr}`);
  assert.doesNotMatch(run.generated, /gadgets/);
  assert.match(run.generated, /widgets::mount\(router\)/);
  assert.match(run.generated, /widgets::ingress\(router, native_dispatch\.clone\(\)\)/);
});

test('build.rs rejects a non-identifier family filename and a private or nested mount', t => {
  const bin = compileBuildRs(t);

  const badName = stageBuildCrate(t, {'bad-name.rs': familySource('bad_name')});
  let run = runBuildRs(bin, badName);
  assert.notEqual(run.status, 0, 'build.rs accepted a non-identifier family filename');
  assert.match(run.stderr, /not a\s+valid Rust module identifier/);

  const privateMount = stageBuildCrate(t, {
    'widgets.rs': [
      'fn mount(router: R) -> R {',
      '    router',
      '}',
      '',
    ].join('\n'),
  });
  run = runBuildRs(bin, privateMount);
  assert.notEqual(run.status, 0, 'build.rs accepted a private fn mount');
  assert.match(run.stderr, /pub\(crate\) fn mount/);

  const nestedMount = stageBuildCrate(t, {
    'widgets.rs': [
      'mod inner {',
      '    pub(crate) fn mount(router: R) -> R {',
      '        router',
      '    }',
      '}',
      '',
    ].join('\n'),
  });
  run = runBuildRs(bin, nestedMount);
  assert.notEqual(run.status, 0, 'build.rs accepted a nested fn mount');
  assert.match(run.stderr, /pub\(crate\) fn mount/);
});

test('only registered annotated handlers count as mounted operations', t => {
  const root = stage(t);
  writeFileSync(path.join(root, ROUTES_DIR, 'widgets.rs'), [
    'fn mount(router: R) -> R {',
    '    router.merge(summary::contract_routes().split_for_parts().0)',
    '}', '',
  ].join('\n'));
  const domain = path.join(root, ROUTES_DIR, '..', 'summary.rs');
  const source = [
    '#[utoipa::path(get, path = "/unused")]',
    'pub async fn unused() {}',
    '#[utoipa::path(post, path = "/api/v2/widgets:batchGet", security(("HTTPBearer" = [])))]',
    'pub async fn batch() {}',
    'pub(crate) fn contract_routes() -> OpenApiRouter<S> {',
    '    OpenApiRouter::new().routes(utoipa_axum::routes!(batch))',
    '}', '',
  ].join('\n');
  writeFileSync(domain, source);
  const routes = parseRegisteredRoutes(readInnerRouterSource(root));
  assert.deepEqual(routes.map(r => r.method + ' ' + r.path), ['POST /api/v2/widgets:batchGet']);
  writeFileSync(domain, source.replace('routes!(batch)', 'routes!(missing)'));
  assert.throws(() => readInnerRouterSource(root), /Missing operation for summary::missing/);
});
