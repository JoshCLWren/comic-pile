import assert from 'node:assert/strict';
import {mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';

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

// Collision-freedom proof (#6895): two branches that each add a different new
// family module file (only) merge without manual resolution, and both
// families' routes are exposed. Neither family touches a shared registration
// list; registration is derived from the files present under the routes dir.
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
