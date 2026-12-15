import assert from 'node:assert/strict';
import {mkdirSync, mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';

import {readInnerRouterSource, ROUTES_DIR} from './route_sources.mjs';
import {parseRegisteredRoutes} from './check_final_legacy_route_guard.mjs';

// A domain whose handlers live in child modules (src/<domain>/<child>.rs)
// registers them as `routes!(child::handler)`; the census has to read the
// annotation from the child file, not from src/<domain>.rs (#6761).
function stage(t) {
  const root = mkdtempSync(path.join(os.tmpdir(), 'route-sources-children-'));
  t.after(() => rmSync(root, {recursive: true, force: true}));
  const src = path.join(root, 'native/roll-service/src');
  mkdirSync(path.join(root, ROUTES_DIR), {recursive: true});
  mkdirSync(path.join(src, 'summary'), {recursive: true});
  writeFileSync(path.join(src, 'lib.rs'),
    'pub fn router(state: S) -> Router {\n    routes::mount_all(Router::new())\n        .with_state(state)\n}\n');
  writeFileSync(path.join(root, ROUTES_DIR, 'widgets.rs'), [
    'fn mount(router: R) -> R {',
    '    router.merge(summary::contract_routes().split_for_parts().0)',
    '}', '',
  ].join('\n'));
  writeFileSync(path.join(src, 'summary.rs'), [
    'mod importing;',
    'pub use importing::import;',
    'pub(crate) fn contract_routes() -> OpenApiRouter<S> {',
    '    OpenApiRouter::new().routes(utoipa_axum::routes!(importing::import))',
    '}', '',
  ].join('\n'));
  return src;
}

test('a domain can register a handler kept in one of its child modules', t => {
  const src = stage(t);
  const child = '#[utoipa::path(post, path = "/api/v2/widgets:import")]\npub async fn import() {}\n';
  writeFileSync(path.join(src, 'summary', 'importing.rs'), child);
  const inner = readInnerRouterSource(path.join(src, '../../..'));
  assert.match(inner, /\.route\("\/api\/v2\/widgets:import", post\(summary::import\)\)/);
  assert.deepEqual(parseRegisteredRoutes(inner).map(r => r.method + ' ' + r.path), ['POST /api/v2/widgets:import']);
});

test('a child-module handler without its annotation fails the census', t => {
  const src = stage(t);
  writeFileSync(path.join(src, 'summary', 'importing.rs'), 'pub async fn other() {}\n');
  assert.throws(() => readInnerRouterSource(path.join(src, '../../..')), /Missing operation for summary::importing::import/);
});
