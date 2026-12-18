import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

import {
  NATIVE_V2_MARKER,
  clientOpenapiSchema,
  isClientSchemaPath,
  markNativeV2Operations,
  mergeNativeRuntimeContract,
  nativeSchemaRenames,
  parseJsonPreservingFloats,
  main as exportMain,
  renderOpenapiSchema,
} from './export_openapi_schema.mjs';
import {
  NativeClientGenerationError,
  main as clientMain,
  methodName,
  renderNativeClient,
  tsType,
} from './generate_native_client.mjs';

import {stageTypesRepo} from './api_artifacts_test_support.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = (rel) => fs.readFileSync(path.join(root, rel), 'utf8');

// The Rust contracts are build outputs (only the snapshot
// frontend/src/generated/openapi.json is committed, #6751). CI produces them in
// `rust-ingress` and sets COMICPILE_REQUIRE_GENERATED=1 so a missing contract
// fails; a Node-only checkout skips the contract-backed tests.
const contractsReady = ['v2-runtime', 'same-path-runtime']
  .every((name) => fs.existsSync(path.join(root, `native/contracts/${name}.openapi.json`)));
const needsContracts = contractsReady || process.env.COMICPILE_REQUIRE_GENERATED === '1'
  ? {}
  : {skip: 'native/contracts/*.openapi.json not generated; run node scripts/generate_api_artifacts.mjs --contracts'};

test('float literals keep their fractional form through render', () => {
  const doc = parseJsonPreservingFloats('{"a": {"minimum": 0.0, "max": 1.5, "n": 3}}');
  assert.equal(renderOpenapiSchema(doc), '{\n  "a": {\n    "max": 1.5,\n    "minimum": 0.0,\n    "n": 3\n  }\n}\n');
});

test('legacy bare /api paths are pruned, versioned and infra paths kept', () => {
  assert.equal(isClientSchemaPath('/api/threads'), false);
  assert.equal(isClientSchemaPath('/api/v1/threads/'), true);
  assert.equal(isClientSchemaPath('/api/v2/roll'), true);
  assert.equal(isClientSchemaPath('/api/metrics'), true);
  assert.equal(isClientSchemaPath('/health'), true);
});

test('native schema colliding with a different legacy schema is renamed, identical is reused', () => {
  const python = {Same: {type: 'string'}, Clash: {type: 'string'}};
  const native = {Same: {type: 'string'}, Clash: {type: 'integer'}};
  assert.deepEqual(nativeSchemaRenames(python, native), {Clash: 'NativeClash'});
  const merged = mergeNativeRuntimeContract(
    {paths: {}, components: {schemas: python}},
    {paths: {'/api/v2/x': {get: {$ref: '#/components/schemas/Clash'}}}, components: {schemas: native}},
  );
  assert.deepEqual(merged.components.schemas.NativeClash, {type: 'integer'});
  assert.equal(merged.paths['/api/v2/x'].get.$ref, '#/components/schemas/NativeClash');
});

test('method names and type rendering', () => {
  assert.equal(methodName('list_threads_documentation'), 'listThreads');
  assert.throws(() => methodName('__'));
  assert.equal(tsType({type: 'array', items: {$ref: '#/components/schemas/Foo'}}), "Array<components['schemas']['Foo']>");
  assert.equal(tsType({anyOf: [{type: 'string'}, {type: 'null'}]}), 'string | null');
});

test('marking rejects a native operation missing from the merged schema', () => {
  assert.throws(
    () => markNativeV2Operations({paths: {}}, {paths: {'/api/v2/missing': {get: {operationId: 'get_missing'}}}}),
    /native operation GET \/api\/v2\/missing is missing from the merged schema/,
  );
});

test('marking flags only native v2 operations and leaves the input untouched', () => {
  const merged = {paths: {'/api/v2/a': {get: {operationId: 'get_a'}, post: {operationId: 'post_a'}}}};
  const marked = markNativeV2Operations(merged, {paths: {'/api/v2/a': {get: {}}}});
  assert.equal(marked.paths['/api/v2/a'].get[NATIVE_V2_MARKER], true);
  assert.equal(marked.paths['/api/v2/a'].post[NATIVE_V2_MARKER], undefined);
  assert.equal(merged.paths['/api/v2/a'].get[NATIVE_V2_MARKER], undefined);
});

const noContent = (id, marked = true) => {
  const operation = {operationId: id, responses: {'204': {description: 'ok'}}};
  if (marked) operation[NATIVE_V2_MARKER] = true;
  return operation;
};

test('client generator selects only operations marked in the snapshot', () => {
  const client = renderNativeClient({paths: {'/api/v2/a': {get: noContent('get_a'), post: noContent('post_a', false)}}});
  assert.match(client, /getA\(/);
  assert.doesNotMatch(client, /postA\(/);
  assert.match(client, /from the committed\n\/\/ snapshot frontend\/src\/generated\/openapi.json/);
});

test('client generator rejects a snapshot with no marked operations', () => {
  assert.throws(
    () => renderNativeClient({paths: {'/api/v2/a': {get: noContent('get_a', false)}}}),
    (err) => err instanceof NativeClientGenerationError && err.message.includes(NATIVE_V2_MARKER),
  );
});

test('client generator rejects duplicate method names', () => {
  assert.throws(
    () => renderNativeClient(
      {paths: {'/api/v2/a': {get: noContent('get_foo')}, '/api/v2/b': {get: noContent('get_foo_documentation')}}},
    ),
    (err) => err instanceof NativeClientGenerationError
      && err.message.includes('duplicate generated method names')
      && err.message.includes('getFoo'),
  );
});

test('renaming a child schema updates and renames its parent', () => {
  const python = {
    Parent: {type: 'object', properties: {x: {$ref: '#/components/schemas/Child'}}},
    Child: {type: 'string'},
  };
  const native = {
    Parent: {type: 'object', properties: {x: {$ref: '#/components/schemas/Child'}}},
    Child: {type: 'integer'},
  };
  const renames = nativeSchemaRenames(python, native);
  assert.deepEqual(renames, {Child: 'NativeChild', Parent: 'NativeParent'});
  const merged = mergeNativeRuntimeContract(
    {paths: {}, components: {schemas: python}},
    {
      paths: {'/api/v2/x': {get: {responses: {'200': {content: {'application/json': {schema: {$ref: '#/components/schemas/Parent'}}}}}}}},
      components: {schemas: native},
    },
  );
  assert.deepEqual(merged.components.schemas.NativeChild, {type: 'integer'});
  assert.deepEqual(merged.components.schemas.NativeParent, {
    type: 'object',
    properties: {x: {$ref: '#/components/schemas/NativeChild'}},
  });
  assert.equal(
    merged.paths['/api/v2/x'].get.responses['200'].content['application/json'].schema.$ref,
    '#/components/schemas/NativeParent',
  );
});

test('reactivate 200 keeps the typed ThreadResponse schema through the collision rename', needsContracts, () => {
  // The python-legacy contract owns the ThreadResponse name, so the merger
  // renames the native schema to NativeThreadResponse (#6756 review). The
  // rename must preserve the typed rust schema (array-of-objects
  // manual_creator_credits), never the lifecycle raw-Value emission.
  const client = clientOpenapiSchema();
  const v2 = parseJsonPreservingFloats(
    fs.readFileSync(path.join(root, 'native/contracts/v2-runtime.openapi.json'), 'utf8'),
  );
  const reactivate = client.paths['/api/v2/threads/{thread_id}:reactivate'].post;
  assert.equal(reactivate.operationId, 'reactivate_thread_v2');
  assert.equal(
    reactivate.responses['200'].content['application/json'].schema.$ref,
    '#/components/schemas/NativeThreadResponse',
  );
  assert.deepEqual(
    client.components.schemas.NativeThreadResponse,
    v2.components.schemas.ThreadResponse,
  );
  assert.deepEqual(
    client.components.schemas.NativeThreadResponse.properties.manual_creator_credits,
    {type: 'array', items: {$ref: '#/components/schemas/ManualCreatorCredit'}},
  );
  for (const [p, schema] of [
    ['/api/v2/threads/{thread_id}/connections', 'ThreadConnectedResponse'],
    ['/api/v2/threads/{thread_id}/readingOrders', 'ThreadReadingOrdersResponse'],
  ]) {
    const op = client.paths[p].get;
    assert.equal(
      op.responses['200'].content['application/json'].schema.$ref,
      `#/components/schemas/${schema}`,
    );
  }
});

test('decimals inside JSON strings are not treated as float literals', () => {
  const doc = parseJsonPreservingFloats('{"d": "Examples: 1.5, 2.5, and 3.5", "x": 2.0}');
  assert.equal(doc.d, 'Examples: 1.5, 2.5, and 3.5');
  assert.equal(renderOpenapiSchema(doc), '{\n  "d": "Examples: 1.5, 2.5, and 3.5",\n  "x": 2.0\n}\n');
});

test('export --check fails on a stale schema without rewriting it, and passes when current', needsContracts, () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 's5431scr-export-'));
  const out = path.join(tmp, 'openapi.json');
  try {
    fs.writeFileSync(out, '{"stale": true}\n');
    const quiet = (fn) => {
      const log = console.log;
      console.log = () => {};
      try {
        return fn();
      } finally {
        console.log = log;
      }
    };
    assert.equal(quiet(() => exportMain(['--check', '--output', out])), 1);
    assert.equal(fs.readFileSync(out, 'utf8'), '{"stale": true}\n');
    assert.equal(quiet(() => exportMain(['--output', out])), 0);
    assert.equal(fs.readFileSync(out, 'utf8'), renderOpenapiSchema(clientOpenapiSchema()));
    assert.equal(quiet(() => exportMain(['--check', '--output', out])), 0);
  } finally {
    fs.rmSync(tmp, {recursive: true, force: true});
  }
});

test('native client --check fails on a stale client without rewriting it, and passes when current', needsContracts, () => {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 's5431scr-client-'));
  const out = path.join(tmp, 'nativeV2Client.ts');
  const quiet = (fn) => {
    const log = console.log;
    console.log = () => {};
    try {
      return fn();
    } finally {
      console.log = log;
    }
  };
  try {
    fs.writeFileSync(out, '// stale\n');
    const schemaOut = path.join(tmp, 'openapi.json');
    fs.writeFileSync(schemaOut, renderOpenapiSchema(clientOpenapiSchema()));
    const clientArgs = ['--schema', schemaOut];
    assert.equal(quiet(() => clientMain(['--check', '--output', out, ...clientArgs])), 1);
    assert.equal(fs.readFileSync(out, 'utf8'), '// stale\n');
    assert.equal(quiet(() => clientMain(['--output', out, ...clientArgs])), 0);
    assert.equal(
      fs.readFileSync(out, 'utf8'),
      renderNativeClient(parseJsonPreservingFloats(fs.readFileSync(schemaOut, 'utf8'))),
    );
    assert.equal(quiet(() => clientMain(['--check', '--output', out, ...clientArgs])), 0);
  } finally {
    fs.rmSync(tmp, {recursive: true, force: true});
  }
});

test('combined type-generator --check rejects stale types and native client without rewriting either', (t) => {
  // Exercise the actual entrypoint with only a committed-style snapshot: no
  // Rust contracts, no cargo and no network. A fake pinned generator binary
  // keeps failures deterministic and never touches the real generated files.
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'comic-pile-types-check-'));
  t.after(() => fs.rmSync(tmp, {recursive: true, force: true}));
  const staged = stageTypesRepo(tmp);
  const run = (flags) => {
    try {
      execFileSync(process.execPath, [staged('scripts/generate_openapi_types.mjs'), ...flags], {
        cwd: tmp,
        env: {...process.env, PATH: '/nonexistent'},
        encoding: 'utf8',
      });
      return 0;
    } catch (error) {
      return error.status;
    }
  };

  const runGenerate = () => run([]);
  const runCheck = () => run(['--check']);
  assert.equal(runGenerate(), 0, 'generation from the snapshot alone must succeed');
  assert.equal(runCheck(), 0, 'current generated artifacts must pass');
  for (const rel of [
    'frontend/src/generated/openapi.ts',
    'frontend/src/generated/nativeV2Client.ts',
  ]) {
    const before = fs.readFileSync(staged(rel), 'utf8');
    fs.writeFileSync(staged(rel), '// deliberately stale\n');
    assert.equal(runCheck(), 1, rel + ' must fail the combined --check');
    assert.equal(fs.readFileSync(staged(rel), 'utf8'), '// deliberately stale\n', rel + ' must not be overwritten');
    fs.writeFileSync(staged(rel), before);
    assert.equal(runCheck(), 0, rel + ' restored to current must pass');
  }
});
