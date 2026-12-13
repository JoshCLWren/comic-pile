import assert from 'node:assert/strict';
import {mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';

import {readInnerRouterSource, ROUTES_DIR} from './route_sources.mjs';
import {parseRegisteredRoutes} from './check_final_legacy_route_guard.mjs';

function stage(t) {
  const root = mkdtempSync(path.join(os.tmpdir(), 'route-sources-'));
  t.after(() => rmSync(root, {recursive: true, force: true}));
  mkdirSync(path.join(root, ROUTES_DIR), {recursive: true});
  mkdirSync(path.join(root, 'api'), {recursive: true});
  mkdirSync(path.join(root, 'native/roll-service/src'), {recursive: true});
  writeFileSync(path.join(root, 'native/roll-service/src/lib.rs'),
    'pub fn router(state: S) -> Router {\n    routes::mount_all(Router::new())\n        .with_state(state)\n}\n');
  // #6754: the Vercel entry registers only its DB-free exceptions and
  // delegates /api/* to the inner router; there is no ingress splice.
  writeFileSync(path.join(root, 'api/native_api.rs'),
    'fn app() -> Router {\n    Router::new()\n        .route("/api/v2/health", get(native_health))\n        .fallback(native_dispatch)\n}\n');
  writeFileSync(path.join(root, ROUTES_DIR, 'widgets.rs'), [
    'pub(crate) fn mount(router: R) -> R {',
    '    router\n        .route("/api/v2/widgets", get(widgets::list).post(widgets::create))',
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
