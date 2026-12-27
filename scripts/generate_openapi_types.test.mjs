import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';

import {stageTypesRepo} from './api_artifacts_test_support.mjs';
import {renderSnapshot} from './generate_api_artifacts.mjs';

test('renderSnapshot sorts keys deterministically and preserves float literals from parsed JSON text', () => {
  const FLOAT_MARK = '__comicpile_float__:';
  const FLOAT_RE = /"(?:[^"\\]|\\.)*"|-?\d+\.\d+(?:[eE][-+]?\d+)?/g;
  const raw = '{"paths":{"/b":{},"/a":{}},"openapi":"3.1.0","info":{"version":"1","title":"t"},"components":{"schemas":{"Z":{"type":"number","minimum":0.0},"A":{"type":"string"}}}}';
  const schema = JSON.parse(raw.replace(FLOAT_RE, (m) => (m.startsWith('"') ? m : JSON.stringify(FLOAT_MARK + m))));
  const rendered = renderSnapshot(schema);
  assert.equal(
    rendered,
    '{\n  "components": {\n    "schemas": {\n      "A": {\n        "type": "string"\n      },\n      "Z": {\n        "minimum": 0.0,\n        "type": "number"\n      }\n    }\n  },\n  "info": {\n    "title": "t",\n    "version": "1"\n  },\n  "openapi": "3.1.0",\n  "paths": {\n    "/a": {},\n    "/b": {}\n  }\n}\n',
  );
});

test('type-generator --check rejects stale types without rewriting them', (t) => {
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
      return error.status ?? 1;
    }
  };

  assert.equal(run(['--check']), 1);
  assert.equal(fs.existsSync(staged('frontend/src/generated/openapi.ts')), false);
  assert.equal(run([]), 0);
  assert.ok(fs.existsSync(staged('frontend/src/generated/openapi.ts')));
  assert.equal(run(['--check']), 0);
});
