// Rust stub crates for route_sources.test.mjs's scratch-crate proof.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';

function compileStub(t, name, source) {
  const dir = mkdtempSync(path.join(os.tmpdir(), `route-${name}-stub-`));
  t.after(() => rmSync(dir, {recursive: true, force: true}));
  const stub = path.join(dir, `${name}.rs`);
  writeFileSync(stub, source);
  const rlib = path.join(dir, `lib${name}.rlib`);
  const res = spawnSync(
    'rustc',
    ['--edition', '2021', '--crate-type', 'rlib', '--crate-name', name, stub, '-o', rlib],
    {encoding: 'utf8'},
  );
  assert.equal(res.status, 0, `compiling the ${name} stub failed:\n${res.stderr}`);
  return rlib;
}

// Minimal axum stand-in providing exactly the surface the generated
// registration and the scratch families name: a generic Router with a
// default state parameter, and handler::Handler<T, ()>.
export function compileAxumStub(t) {
  return compileStub(t, 'axum', [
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
}

// Minimal utoipa stand-in for the generated openapi_all aggregator: the
// OpenApi root and the two methods the generated registration names. A real
// utoipa would contribute paths/schemas, but this proof only cares that the
// derived registration compiles and stays wired to each family.
export function compileUtoipaStub(t) {
  return compileStub(t, 'utoipa', [
    'pub mod openapi {',
    '    #[derive(Default)]',
    '    pub struct OpenApi;',
    '',
    '    impl OpenApi {',
    '        pub fn merge_from(self, _other: OpenApi) -> OpenApi {',
    '            self',
    '        }',
    '    }',
    '}',
    '',
  ].join('\n'));
}
