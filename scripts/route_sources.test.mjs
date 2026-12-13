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
