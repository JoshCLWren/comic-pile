import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {test} from 'node:test';
import {
  applyStaticCsp,
  fragmentVercelRoutes,
  generateVercel,
  loadFragmentFiles,
  routeRegex,
  STATIC_CSP,
} from './generate_vercel_routes.mjs';
import {CANONICAL_BUILDS} from './vercel_builds.mjs';

const ROLL = '/api/native_api.rs';
const FALLBACK = '/api(?:/.*)?';

function baseConfig() {
  return {routes: [
    {src: '/api/v2/health', methods: ['GET'], dest: ROLL},
    {src: '/api/v1/stale', methods: ['GET'], dest: '/api/retired.ingress'},
    {src: FALLBACK, dest: ROLL},
    {src: '^/(?:openapi\\.json|docs|redoc|health)$', status: 404},
    {
      src: '/(.*)',
      dest: '/index.html',
      headers: {
        'Content-Security-Policy': "default-src 'self'; script-src 'self' 'unsafe-inline';",
        'X-ComicPile-Frontend': 'vercel-static',
      },
    },
  ]};
}

function fragments() {
  return [
    {family: 'tags', defaults: {}, operations: [
      {method: 'GET', path: '/api/v1/tags/', dest: ROLL, src: '^/api/v1/tags/$'},
      {method: 'POST', path: '/api/v1/tags/', dest: ROLL, src: '^/api/v1/tags/$'},
    ]},
    {family: 'creators', defaults: {}, operations: [
      {method: 'GET', path: '/api/v1/creators', dest: ROLL, src: '^/api/v1/creators$'},
    ]},
  ];
}

function resolve(config, method, path) {
  return config.routes.find(route => (!route.methods || route.methods.includes(method))
    && new RegExp(`^(?:${route.src})$`).test(path))?.dest;
}

test('static route CSP never permits script eval or inline scripts', () => {
  const old = "default-src 'self'; script-src 'self' 'unsafe-inline' 'unsafe-eval'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com;";
  const staticRoutes = [
    {src: '/', dest: '/index.html', headers: {'Content-Security-Policy': old, 'X-ComicPile-Frontend': 'vercel-static'}},
    {src: '/(login|roll|queue)(\\.html)?', dest: '/$1.html', headers: {'Content-Security-Policy': old, 'X-Robots-Tag': 'noindex, nofollow'}},
    {src: '/(.*)', dest: '/index.html', headers: {'Content-Security-Policy': old}},
  ];
  const config = {routes: [...staticRoutes, {src: '/assets/.+', continue: true, headers: {'Cache-Control': 'immutable'}}]};
  const generated = applyStaticCsp(config);
  const headers = generated.routes.filter(route => route.headers?.['Content-Security-Policy'])
    .map(route => route.headers['Content-Security-Policy']);
  assert.equal(headers.length, 3);
  for (const csp of headers) {
    assert.equal(csp, STATIC_CSP);
    assert.equal(csp.includes('unsafe-eval'), false);
    assert.equal(/script-src[^;]*unsafe-inline/.test(csp), false);
    // Style inline is a separate, independently justified exception.
    assert.equal(/style-src[^;]*unsafe-inline/.test(csp), true);
  }
  assert.deepEqual(generated.routes[0].headers['X-ComicPile-Frontend'], 'vercel-static');
  assert.deepEqual(generated.routes[1].headers['X-Robots-Tag'], 'noindex, nofollow');
  assert.deepEqual(generated.routes[3].headers, {'Cache-Control': 'immutable'});
  assert.equal(applyStaticCsp(generated).routes[0].headers['Content-Security-Policy'], STATIC_CSP);
});

test('static CSP lets die-texture cover blobs load without widening scripts', () => {
  const directive = name => STATIC_CSP.split(';').map(d => d.trim().split(/\s+/)).find(d => d[0] === name) ?? [];
  assert(directive('img-src').includes('blob:'));
  assert(!directive('script-src').includes('blob:'));
  assert(!directive('connect-src').includes('blob:'));
});

test('routeRegex is anchored and treats parameters as single path segments', () => {
  assert(new RegExp(routeRegex('/api/v1/threads/{id}')).test('/api/v1/threads/7'));
  assert(!new RegExp(routeRegex('/api/v1/threads/{id}')).test('/api/v1/threads/7/other'));
  assert(new RegExp(routeRegex('/api/{path:path}')).test('/api/a/b/c'));
});

test('fragment grouping is native-only, method-aware and deterministic', () => {
  const routes = fragmentVercelRoutes(fragments(), baseConfig().routes);
  assert.deepEqual(routes, [
    {src: '^/api/v1/creators$', methods: ['GET'], dest: ROLL},
    {src: '^/api/v1/tags/$', methods: ['GET', 'POST'], dest: ROLL},
  ]);
  assert.equal(routes.some(route => route.methods.includes('OPTIONS')), false);
  assert.deepEqual(fragmentVercelRoutes(fragments(), baseConfig().routes), routes);
});

test('fragment operations may inherit their native destination and source from the previous document', () => {
  const previous = [{src: '^/api/v1/tags/$', methods: ['GET'], dest: ROLL}];
  const inherited = fragmentVercelRoutes([{family: 'tags', defaults: {}, operations: [
    {method: 'GET', path: '/api/v1/tags/'},
  ]}], previous);
  assert.deepEqual(inherited, [{src: '^/api/v1/tags/$', methods: ['GET'], dest: ROLL}]);
});

test('non-native fragment destinations are rejected', () => {
  assert.throws(() => fragmentVercelRoutes([{family: 'retired', defaults: {}, operations: [
    {method: 'GET', path: '/api/v1/retired', dest: '/api/retired.ingress'},
  ]}], baseConfig().routes), /unknown destination/);
});

test('the removed native_roll fragment destination is rejected', () => {
  assert.throws(() => fragmentVercelRoutes([{family: 'retired', defaults: {}, operations: [
    {method: 'GET', path: '/api/v1/retired', dest: '/api/native_roll.rs'},
  ]}], baseConfig().routes), /unknown destination/);
});

test('generation emits canonical builds, drops retired API ingress and keeps static routes', () => {
  const generated = generateVercel(baseConfig(), fragments());
  assert.deepEqual(generated.builds, CANONICAL_BUILDS);
  assert.equal(generated.routes.some(route => route.dest === '/api/retired.ingress'), false);
  assert.equal(generated.routes.some(route => route.src === '/api/v1/stale'), false);
  assert.deepEqual(generated.routes.find(route => route.src === FALLBACK), {src: FALLBACK, dest: ROLL});
  assert.deepEqual(generated.routes.find(route => route.src === '^/(?:openapi\\.json|docs|redoc|health)$'),
    {src: '^/(?:openapi\\.json|docs|redoc|health)$', status: 404});
  assert.equal(generated.routes.at(-1).headers['X-ComicPile-Frontend'], 'vercel-static');
  assert.equal(generated.routes.at(-1).headers['Content-Security-Policy'], STATIC_CSP);
  // Every retired path still resolves to the Rust catch-all.
  assert.equal(resolve(generated, 'GET', '/api/v1/stale'), ROLL);
  assert.equal(resolve(generated, 'POST', '/api/v1/tags/7'), ROLL);
});

test('a stale previous artifact regenerates to the canonical native_api ingress', () => {
  const staleConfig = {
    ...baseConfig(),
    routes: baseConfig().routes.map(route => (
      route.dest === ROLL ? {...route, dest: '/api/native_roll.rs'} : route
    )),
  };
  const generated = generateVercel(staleConfig, fragments());
  assert.deepEqual(generated.builds, CANONICAL_BUILDS);
  assert.equal(generated.routes.some(route => route.dest === '/api/native_roll.rs'), false);
  assert.deepEqual(generated.routes.find(route => route.src === FALLBACK), {src: FALLBACK, dest: ROLL});
  assert.deepEqual(generateVercel(generated, fragments()), generated);
});

test('current fragments regenerate their own artifact byte-for-byte with canonical ingress', () => {
  const deployed = JSON.parse(readFileSync('vercel.json', 'utf8'));
  const first = generateVercel(deployed, loadFragmentFiles());
  const second = generateVercel(first, loadFragmentFiles());
  assert.equal(
    JSON.stringify(second, null, 2) + '\n',
    JSON.stringify(first, null, 2) + '\n',
  );
  assert.equal(first.routes.some(route => route.dest === ROLL), true);
  assert.equal(first.routes.some(route => route.dest === '/api/native_roll.rs'), false);
  for (const route of first.routes) {
    if ((route.src ?? '').startsWith('/api') || (route.src ?? '').startsWith('^/api/')) {
      assert.equal(route.dest, ROLL, `${route.src} resolves to the canonical ingress`);
    }
  }
});

test('fragment config derives active crons and drops retired rewrites', () => {
  const repairCron = {path: '/api/v2/maintenance/comicvine-metadata-repairs', schedule: '0 10 * * *'};
  const releaseCron = {path: '/api/v2/cron/release-sync', schedule: '0 9 * * *'};
  const config = {
    crons: [releaseCron, repairCron],
    routes: [
      ...baseConfig().routes,
      {src: repairCron.path, methods: ['GET'], dest: ROLL},
    ],
  };
  const configured = fragments().map((fragment, index) => index === 0
    ? {...fragment, vercel_generation: {
      crons: [releaseCron],
      retired_rewrite_srcs: [repairCron.path],
    }}
    : fragment);
  const generated = generateVercel(config, configured);
  assert.deepEqual(generated.crons, [releaseCron]);
  assert.equal(generated.routes.some(route => route.src === repairCron.path), false);
  // The retired path still resolves through the native catch-all.
  assert.equal(resolve(generated, 'GET', repairCron.path), ROLL);
  assert.deepEqual(generateVercel(generated, configured), generated);
});

test('generation is byte-stable across a second regeneration', () => {
  const first = generateVercel(baseConfig(), fragments());
  const second = generateVercel(first, fragments());
  assert.deepEqual(second, first);
  assert.equal(JSON.stringify(second, null, 2), JSON.stringify(first, null, 2));
});

test('generation requires fragments but not a canonical previous baseline', () => {
  assert.throws(() => generateVercel(baseConfig(), []), /without route fragments/);
  const generated = generateVercel({routes: [{src: FALLBACK, dest: ROLL}]}, fragments());
  assert.deepEqual(generated.routes.find(route => route.src === FALLBACK), {src: FALLBACK, dest: ROLL});
  assert.equal(generated.routes.some(route => route.dest === ROLL), true);
});
