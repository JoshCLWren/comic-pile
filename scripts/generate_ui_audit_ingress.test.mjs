import assert from 'node:assert/strict';
import {test} from 'node:test';
import {renderAuditIngress} from './generate_ui_audit_ingress.mjs';

test('audit ingress preserves production method/path routing and native priority', () => {
  const config = {routes: [
    {src: '^/api/v2/auth/login$', methods: ['POST'], dest: '/api/native_api.rs'},
    {src: '^/api/v2/queue-exclusions/restore$', methods: ['POST', 'OPTIONS'], dest: '/api/native_api.rs'},
    {src: '^/api/v1/threads/[^/]+/issues$', methods: ['GET'], dest: '/api/native_api.rs'},
    {src: '/api(?:/.*)?', dest: '/api/native_api.rs'},
  ]};
  const nginx = renderAuditIngress(config);
  assert.match(nginx, /default rust;/);
  assert.match(nginx, /~\^\(\?:POST\):\(\?:\/api\/v2\/auth\/login\)\$ rust;/);
  assert.match(nginx, /~\^\(\?:POST\|OPTIONS\):\(\?:\/api\/v2\/queue-exclusions\/restore\)\$ rust;/);
  assert(nginx.indexOf('auth/login') < nginx.indexOf('/restore'));
  assert.match(nginx, /proxy_pass \$audit_api_upstream;/);
  // The Rust service stamps x-comicpile-api-runtime itself; the ingress must
  // not duplicate it or browsers observe "rust, rust".
  assert(!nginx.includes('add_header X-ComicPile-API-Runtime'));
  // #6765: readiness probes use /api/v2/health through the /api/ block.
  assert.doesNotMatch(nginx, /location = \/health/);
  assert.match(nginx, /root \/usr\/share\/nginx\/html;/);
});

test('a stale native_roll manifest regenerates canonical audit routing', () => {
  const canonical = {routes: [
    {src: '^/api/v2/ping$', methods: ['GET'], dest: '/api/native_api.rs'},
    {src: '/api(?:/.*)?', dest: '/api/native_api.rs'},
  ]};
  const stale = {
    builds: [{src: 'api/native_roll.rs', use: '@vercel/rust'}],
    routes: canonical.routes.map(route => ({...route, dest: '/api/native_roll.rs'})),
  };
  assert.equal(renderAuditIngress(stale), renderAuditIngress(canonical));
});

test('the removed native_roll destination is rejected in a canonical manifest', () => {
  assert.throws(() => renderAuditIngress({routes: [
    {src: '^/api/v2/ping$', methods: ['GET'], dest: '/api/native_roll.rs'},
    {src: '/api(?:/.*)?', dest: '/api/native_api.rs'},
  ]}), /Unknown API destination/);
  assert.throws(() => renderAuditIngress({routes: [
    {src: '^/api/v2/ping$', methods: ['GET'], dest: '/api/native_api.rs'},
    {src: '/api(?:/.*)?', dest: '/api/native_roll.rs'},
  ]}), /fallback must use Rust/);
});

test('audit ingress rejects retired API destinations instead of routing them to Rust', () => {
  assert.throws(() => renderAuditIngress({routes: [
    {src: '^/api/v1/legacy$', methods: ['GET'], dest: '/api/retired.ingress'},
    {src: '/api(?:/.*)?', dest: '/api/native_api.rs'},
  ]}), /Unknown API destination/);
});

test('audit ingress rejects a non-Rust catch-all or unknown API runtime', () => {
  assert.throws(() => renderAuditIngress({routes: [
    {src: '^/api/v2/ping$', methods: ['GET'], dest: '/api/native_api.rs'},
    {src: '/api(?:/.*)?', dest: '/api/retired.ingress'},
  ]}), /fallback must use Rust/);
  assert.throws(() => renderAuditIngress({routes: [
    {src: '^/api/v2/ping$', methods: ['GET'], dest: '/api/unknown.py'},
    {src: '/api(?:/.*)?', dest: '/api/native_api.rs'},
  ]}), /Unknown API destination/);
});

test('catch-all-only production config renders a valid audit ingress (#6752)', () => {
  const config = {routes: [{src: '/api(?:/.*)?', dest: '/api/native_api.rs'}]};
  const nginx = renderAuditIngress(config);
  assert.match(nginx, /default rust;/);
  assert.match(nginx, /proxy_pass \$audit_api_upstream;/);
});
