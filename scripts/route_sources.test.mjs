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
  mkdirSync(path.join(root, 'native/roll-service/src'), {recursive: true});
  writeFileSync(path.join(root, 'native/roll-service/src/lib.rs'),
    'pub fn router(state: S) -> Router {\n    routes::mount_all(Router::new())\n        .with_state(state)\n}\n');
  writeFileSync(path.join(root, 'native/roll-service/src/ingress.rs'),
    'pub fn ingress_app_with_dispatch<D, T>(build_info: B, dispatch: D) -> Router {\n    let router = Router::new()\n        .route("/api/v2/health", get(native_health));\n    ingress_all(router, dispatch)\n}\n');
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
//
// Listing the generated text is not enough. The scratch crate copies the
// real src/routes/mod.rs verbatim (its `include!(env!("ROUTES_GENERATED_SRC"))`
// line included) and rustc compiles it against the generated file, with a
// crate root that calls routes::mount_all/routes::ingress_all. A generated
// registration that does not compile through that real include path -- a
// wrong #[path], a missing family module, a mount/ingress call with the
// wrong signature, a broken include -- fails this test at compile time.
const REPO_ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const BUILD_RS = path.join(REPO_ROOT, 'native', 'roll-service', 'build.rs');
const REAL_ROUTES_MOD_RS = path.join(
  REPO_ROOT, 'native', 'roll-service', 'src', 'routes', 'mod.rs',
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
  // Compilable stand-in with the real family signatures (see routes/auth.rs):
  // the generated mount_all/ingress_all must type-check against these.
  return [
    `// Scratch ${name} family.`,
    'use crate::*;',
    '',
    'pub(crate) fn mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {',
    '    router',
    '}',
    '',
    'pub fn ingress<D, T>(router: Router, native_dispatch: D) -> Router',
    'where',
    "    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,",
    "    T: 'static,",
    '{',
    '    let _ = native_dispatch;',
    '    router',
    '}',
    '',
  ].join('\n');
}

// A scratch crate as build.rs sees it and as rustc later compiles it:
// src/routes/mod.rs is the real central file copied verbatim (never edited
// when a family is added; build.rs excludes it from the scan), and the
// crate root calls the generated mount_all/ingress_all so a registration
// that compiles only on paper -- or not at all -- fails compilation here.
function stageBuildCrate(t, files) {
  const root = mkdtempSync(path.join(os.tmpdir(), 'build-rs-crate-'));
  t.after(() => rmSync(root, {recursive: true, force: true}));
  mkdirSync(path.join(root, 'src', 'routes'), {recursive: true});
  writeFileSync(
    path.join(root, 'src', 'routes', 'mod.rs'),
    readFileSync(REAL_ROUTES_MOD_RS, 'utf8'),
  );
  writeFileSync(path.join(root, 'src', 'lib.rs'), [
    // A dropped seam call leaves a family fn or callback macro unused, so
    // compilation through the real mod.rs becomes the behavioural assertion.
    '#![deny(dead_code, unused_macros)]',
    'pub mod routes;',
    '',
    'pub use std::sync::Arc;',
    '',
    'pub use axum::Router;',
    '',
    'pub struct AppState;',
    '',
    'pub fn check_mount(router: Router<Arc<AppState>>) -> Router<Arc<AppState>> {',
    '    routes::mount_all(router)',
    '}',
    '',
    'pub fn check_ingress<D, T>(router: Router, native_dispatch: D) -> Router',
    'where',
    "    D: axum::handler::Handler<T, ()> + Clone + Send + Sync + 'static,",
    "    T: 'static,",
    '{',
    '    routes::ingress_all(router, native_dispatch)',
    '}',
    '',
  ].join('\n'));
  for (const [name, source] of Object.entries(files))
    writeFileSync(path.join(root, 'src', 'routes', name), source);
  return root;
}

// Minimal axum stand-in providing exactly the surface the generated
// registration and the scratch families name: a generic Router with a
// default state parameter, and handler::Handler<T, ()>.
function compileAxumStub(t) {
  const dir = mkdtempSync(path.join(os.tmpdir(), 'route-axum-stub-'));
  t.after(() => rmSync(dir, {recursive: true, force: true}));
  const stub = path.join(dir, 'axum.rs');
  writeFileSync(stub, [
    'pub struct Router<S = ()> {',
    '    _state: std::marker::PhantomData<S>,',
    '}',
    '',
    'impl<S> Router<S> {',
    '    pub fn new() -> Self {',
    '        Self { _state: std::marker::PhantomData }',
    '    }',
    '}',
    '',
    'pub mod handler {',
    '    pub trait Handler<T, S = ()> {}',
    '}',
    '',
  ].join('\n'));
  const rlib = path.join(dir, 'libaxum.rlib');
  const res = spawnSync('rustc',
    ['--edition', '2021', '--crate-type', 'rlib', '--crate-name', 'axum', stub, '-o', rlib],
    {encoding: 'utf8'});
  assert.equal(res.status, 0, `compiling the axum stub failed:\n${res.stderr}`);
  return rlib;
}

// Compile the scratch crate through the real routes/mod.rs include path:
// ROUTES_GENERATED_SRC points rustc at the file build.rs just generated,
// exactly as Cargo's cargo:rustc-env line does for the real crate.
function compileScratchCrate(root, axumRlib) {
  const generated = path.join(root, 'out', 'routes_generated.rs');
  const res = spawnSync(
    'rustc',
    [
      '--edition', '2021', '--crate-type', 'rlib', '--crate-name', 'scratch_proof',
      path.join(root, 'src', 'lib.rs'), '--extern', `axum=${axumRlib}`,
      '-o', path.join(root, 'scratch.rlib'),
    ],
    {encoding: 'utf8', env: {...process.env, ROUTES_GENERATED_SRC: generated}},
  );
  assert.equal(res.status, 0, 'scratch crate failed to compile the generated registration ' +
    `through the real routes/mod.rs include path:\n${res.stderr}`);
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

const families = (generated, name) => new RegExp(`macro_rules! ${name} \\{[\\s\\S]*?\\n    \\};`).exec(generated)?.[0] ?? '';

test('build.rs registers a new family file without editing routes/mod.rs and drops it when removed', t => {
  const bin = compileBuildRs(t);
  const axumRlib = compileAxumStub(t);
  const root = stageBuildCrate(t, {
    'widgets.rs': familySource('widgets'),
    'gadgets.rs': familySource('gadgets'),
  });

  let run = runBuildRs(bin, root);
  assert.equal(run.status, 0, `build.rs failed:\n${run.stderr}`);
  for (const family of ['widgets', 'gadgets']) {
    const registration = new RegExp(`\\$callback!\\(${family}, "${family}\\.rs"`);
    assert.match(families(run.generated, 'for_each_mounted_route_family'), registration);
    assert.match(families(run.generated, 'for_each_ingress_route_family'), registration);
  }
  // The generated registration compiles through the real include path.
  compileScratchCrate(root, axumRlib);
  // The central file was never touched for the new family.
  assert.equal(
    readFileSync(path.join(root, 'src', 'routes', 'mod.rs'), 'utf8'),
    readFileSync(REAL_ROUTES_MOD_RS, 'utf8'),
  );

  rmSync(path.join(root, 'src', 'routes', 'gadgets.rs'));
  run = runBuildRs(bin, root);
  assert.equal(run.status, 0, `build.rs failed after removal:\n${run.stderr}`);
  assert.doesNotMatch(run.generated, /gadgets/);
  // The surviving family is still registered, not just the removed one gone.
  for (const macro of ['for_each_mounted_route_family', 'for_each_ingress_route_family'])
    assert.match(families(run.generated, macro), /\$callback!\(widgets, "widgets\.rs"/);
  // And the shrunk registration still compiles (no stale gadgets module).
  compileScratchCrate(root, axumRlib);
});

test('build.rs output is checkout-independent and embeds no absolute path', t => {
  const bin = compileBuildRs(t);
  const first = stageBuildCrate(t, {'widgets.rs': familySource('widgets')});
  const second = stageBuildCrate(t, {'widgets.rs': familySource('widgets')});
  const [a, b] = [runBuildRs(bin, first), runBuildRs(bin, second)];
  assert.deepEqual([a.status, b.status], [0, 0], `${a.stderr}\n${b.stderr}`);
  assert.equal(a.generated, b.generated, 'checkout path leaked into generated registration');
  for (const literal of [...a.generated.matchAll(/"([^"]*)"/g)].map(m => m[1]))
    assert.ok(!path.isAbsolute(literal) && !/^[A-Za-z]:[\\/]/.test(literal), `absolute: ${literal}`);
});

test('build.rs rejects invalid family names and private, nested, or commented-out mounts', t => {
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

  // Flush-left indentation must not fool the check either: only brace
  // depth decides what is top-level.
  const unindentedNested = stageBuildCrate(t, {
    'widgets.rs': [
      'mod inner {',
      'pub(crate) fn mount(router: R) -> R {',
      'router',
      '}',
      '}',
      '',
    ].join('\n'),
  });
  run = runBuildRs(bin, unindentedNested);
  assert.notEqual(run.status, 0, 'build.rs accepted an unindented nested fn mount');
  assert.match(run.stderr, /pub\(crate\) fn mount/);

  // A nested block comment containing a flush-left mount is still a
  // comment (Rust block comments nest; closing the inner one must not
  // resurrect the declaration).
  const commentedMount = stageBuildCrate(t, {
    'widgets.rs': [
      '/* outer /* inner */',
      'pub(crate) fn mount(router: R) -> R {',
      'router',
      '}',
      'still outer */',
      '',
    ].join('\n'),
  });
  run = runBuildRs(bin, commentedMount);
  assert.notEqual(run.status, 0, 'build.rs accepted a mount inside a block comment');
  assert.match(run.stderr, /pub\(crate\) fn mount/);

  const stringMount = stageBuildCrate(t, {
    'widgets.rs': [
      'const FAKE: &str = "pub(crate) fn mount(router: R) -> R { router }";',
      '',
    ].join('\n'),
  });
  run = runBuildRs(bin, stringMount);
  assert.notEqual(run.status, 0, 'build.rs accepted a mount inside a string literal');
  assert.match(run.stderr, /pub\(crate\) fn mount/);

  // Family-name contract: plain keywords, raw path keywords, a leading
  // digit and non-ASCII stems are rejected loudly. Non-ASCII rejection
  // is the documented narrower-than-Rust contract (see build.rs).
  for (const badFile of ['type.rs', 'r#crate.rs', '9lives.rs', 'café.rs']) {
    const bad = stageBuildCrate(t, {[badFile]: familySource('widgets')});
    run = runBuildRs(bin, bad);
    assert.notEqual(run.status, 0, `build.rs accepted family file ${badFile}`);
    assert.match(run.stderr, /not a\s+valid Rust module identifier/);
  }

  // A raw keyword stem stays raw and compiles through the real include path.
  const rawType = stageBuildCrate(t, {'r#type.rs': familySource('type')});
  run = runBuildRs(bin, rawType);
  assert.equal(run.status, 0, `build.rs rejected r#type.rs:\n${run.stderr}`);
  assert.match(run.generated, /\$callback!\(r#type, "r#type\.rs"/);
  // And the raw-keyword registration actually compiles through the
  // real include path, not just looks right as text.
  compileScratchCrate(rawType, compileAxumStub(t));
});

test('build.rs rejects raw-identifier twins that normalize to the same module', t => {
  const bin = compileBuildRs(t);

  // `r#foo` is the same Rust module as `foo`: each stem is valid on
  // its own, but emitting both would declare the module twice.
  const twins = stageBuildCrate(t, {
    'foo.rs': familySource('foo'),
    'r#foo.rs': familySource('foo'),
  });
  let run = runBuildRs(bin, twins);
  assert.notEqual(run.status, 0, 'build.rs accepted foo.rs plus r#foo.rs');
  assert.match(run.stderr, /both\s+normalize to the same Rust module identifier `foo`/);
  assert.match(run.stderr, /`r#foo`/);
  assert.equal(run.generated, '', 'build.rs emitted a registration for duplicate modules');

  // The underscore spelling is the same normalization class.
  const underscoredTwins = stageBuildCrate(t, {
    '_foo.rs': familySource('_foo'),
    'r#_foo.rs': familySource('_foo'),
  });
  run = runBuildRs(bin, underscoredTwins);
  assert.notEqual(run.status, 0, 'build.rs accepted _foo.rs plus r#_foo.rs');
  assert.match(run.stderr, /both\s+normalize to the same Rust module identifier `_foo`/);

  // A repeated `.rs` suffix trims to the same stem, so it is the
  // same duplicate-module collision by another spelling.
  const repeatedSuffix = stageBuildCrate(t, {
    'foo.rs': familySource('foo'),
    'foo.rs.rs': familySource('foo'),
  });
  run = runBuildRs(bin, repeatedSuffix);
  assert.notEqual(run.status, 0, 'build.rs accepted foo.rs plus foo.rs.rs');
  assert.match(run.stderr, /both\s+normalize to the same Rust module identifier `foo`/);

  // `r#foo` alone was accepted before this check and stays accepted,
  // generated verbatim and compiling through the real include path.
  const rawAlone = stageBuildCrate(t, {'r#foo.rs': familySource('foo')});
  run = runBuildRs(bin, rawAlone);
  assert.equal(run.status, 0, `build.rs rejected r#foo.rs alone:\n${run.stderr}`);
  assert.match(run.generated, /\$callback!\(r#foo, "r#foo\.rs"/);
  compileScratchCrate(rawAlone, compileAxumStub(t));

  // Distinct Rust identifiers are not over-rejected: normalization
  // strips only the raw prefix, never case or a leading underscore.
  const distinct = stageBuildCrate(t, {
    'foo.rs': familySource('foo'),
    '_foo.rs': familySource('_foo'),
    'Foo.rs': familySource('Foo'),
  });
  run = runBuildRs(bin, distinct);
  assert.equal(run.status, 0, `build.rs rejected distinct foo/_foo/Foo modules:\n${run.stderr}`);
  for (const family of ['foo', '_foo', 'Foo'])
    assert.match(run.generated, new RegExp(`\\$callback!\\(${family}, "${family}\\.rs"`));
  compileScratchCrate(distinct, compileAxumStub(t));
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

test('a shared path can register a sibling module handler', t => {
  const root = stage(t);
  writeFileSync(path.join(root, ROUTES_DIR, 'widgets.rs'), [
    'fn mount(router: R) -> R {',
    '    router.merge(summary::contract_routes().split_for_parts().0)',
    '}', '',
  ].join('\n'));
  const src = path.join(root, ROUTES_DIR, '..');
  writeFileSync(path.join(src, 'summary.rs'), [
    '#[utoipa::path(delete, path = "/api/v2/widgets/{id}")]',
    'pub async fn remove() {}',
    'pub(crate) fn contract_routes() -> OpenApiRouter<S> {',
    '    OpenApiRouter::new().routes(utoipa_axum::routes!(',
    '        remove,',
    '        crate::legacy::read',
    '    ))',
    '}', '',
  ].join('\n'));
  const legacy = '#[utoipa::path(get, path = "/api/v2/widgets/{id}")]\npub async fn read() {}\n';
  writeFileSync(path.join(src, 'legacy.rs'), legacy);
  const routes = parseRegisteredRoutes(readInnerRouterSource(root));
  assert.deepEqual(routes.map(r => r.method + ' ' + r.path).sort(),
    ['DELETE /api/v2/widgets/{id}', 'GET /api/v2/widgets/{id}']);
  writeFileSync(path.join(src, 'legacy.rs'), legacy.replace('fn read', 'fn other'));
  assert.throws(() => readInnerRouterSource(root), /Missing operation for summary::crate::legacy::read/);
});
