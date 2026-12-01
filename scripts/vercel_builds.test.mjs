import assert from 'node:assert/strict';
import {test} from 'node:test';
import {
  assertSingleNativeIngress,
  canonicalNativeDest,
  CANONICAL_BUILDS,
  previousNativeDest,
  RUST_BUILD_SRC,
  RUST_DEST,
  withCanonicalBuilds,
} from './vercel_builds.mjs';

test('canonical builds compile api/native_api.rs and one static build', () => {
  assert.deepEqual(CANONICAL_BUILDS.map(build => [build.src, build.use]), [
    [RUST_BUILD_SRC, '@vercel/rust'],
    ['package.json', '@vercel/static-build'],
  ]);
  assert.equal(RUST_BUILD_SRC, 'api/native_api.rs');
  assert.equal(RUST_DEST, '/api/native_api.rs');
  const document = withCanonicalBuilds({routes: [{src: '/api(?:/.*)?', dest: RUST_DEST}]});
  assert.equal(assertSingleNativeIngress(document), document);
});

test('input destinations are passed through without the removed entrypoint alias', () => {
  assert.equal(canonicalNativeDest('/api/native_api.rs'), '/api/native_api.rs');
  assert.equal(canonicalNativeDest('/api/native_roll.rs'), '/api/native_roll.rs');
  assert.equal(canonicalNativeDest('/api/retired.ingress'), '/api/retired.ingress');
  assert.equal(canonicalNativeDest(undefined), undefined);
  assert.equal(canonicalNativeDest(null), null);
  assert.equal(canonicalNativeDest(42), 42);
});

test('a stale previous manifest ingress is derived from its Rust build source', () => {
  const stale = withCanonicalBuilds({routes: []});
  stale.builds[0] = {src: 'api/native_roll.rs', use: '@vercel/rust'};
  assert.equal(previousNativeDest(stale), '/api/native_roll.rs');
  assert.equal(previousNativeDest(withCanonicalBuilds({routes: []})), null);
  assert.equal(previousNativeDest({builds: [
    {src: 'api/one.rs', use: '@vercel/rust'},
    {src: 'api/two.rs', use: '@vercel/rust'},
  ]}), null);
});

test('the native_api destination satisfies the single-ingress invariant', () => {
  const document = withCanonicalBuilds({routes: [
    {src: '^/api/v2/ping$', methods: ['GET'], dest: RUST_DEST},
    {src: '/api(?:/.*)?', dest: RUST_DEST},
  ]});
  assert.equal(assertSingleNativeIngress(document), document);
});

test('the removed native_roll destination is rejected', () => {
  const document = withCanonicalBuilds({routes: [
    {src: '^/api/v2/ping$', methods: ['GET'], dest: '/api/native_roll.rs'},
  ]});
  assert.throws(() => assertSingleNativeIngress(document), /targets retired ingress/);
});

test('a second @vercel/rust build is rejected', () => {
  const document = withCanonicalBuilds({routes: []});
  document.builds.splice(1, 0, {src: 'api/native_issue.rs', use: '@vercel/rust'});
  assert.throws(
    () => assertSingleNativeIngress(document),
    /exactly one api\/native_api\.rs @vercel\/rust build/,
  );
});

test('retired Issue and Python API destinations are rejected', () => {
  for (const dest of ['/api/native_issue.rs', '/api/index.py']) {
    const document = withCanonicalBuilds({
      routes: [{src: '^/api/v2/issues/[0-9]+$', methods: ['PATCH'], dest}],
    });
    assert.throws(() => assertSingleNativeIngress(document), /targets retired ingress/);
  }
});

test('a missing static build is rejected', () => {
  const document = withCanonicalBuilds({routes: []});
  document.builds = [{src: RUST_BUILD_SRC, use: '@vercel/rust'}];
  assert.throws(() => assertSingleNativeIngress(document), /exactly one package.json static build/);
});
