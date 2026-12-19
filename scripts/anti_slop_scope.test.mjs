import assert from 'node:assert/strict';
import {cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync} from 'node:fs';
import {spawnSync} from 'node:child_process';
import {tmpdir} from 'node:os';
import path from 'node:path';
import {fileURLToPath} from 'node:url';
import test from 'node:test';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

function readJson(filePath) {
  return JSON.parse(readFileSync(path.join(repoRoot, filePath), 'utf8'));
}

function readJsonc(filePath) {
  const text = readFileSync(path.join(repoRoot, filePath), 'utf8');
  const withoutComments = text.replace(/\/\/.*$/gm, '');
  const withoutTrailingCommas = withoutComments.replace(/,(\s*[}\]])/g, '$1');
  return JSON.parse(withoutTrailingCommas);
}

test('root and frontend anti-slop scripts resolve to the same repo-wide scope', () => {
  const rootScript = readJson('package.json').scripts['lint:anti-slop'];
  const frontendScript = readJson('frontend/package.json').scripts['lint:anti-slop'];

  assert.equal(
    rootScript.trim(),
    'oxlint -c .oxlintrc.json .',
    'root lint:anti-slop must run the committed configuration directly across the whole repository',
  );
  assert.equal(
    frontendScript.trim(),
    'cd .. && pnpm run lint:anti-slop',
    'frontend lint:anti-slop must delegate to the root script so both entrypoints share one scope',
  );
});

test('shared anti-slop config excludes .github from the repo-wide gate', () => {
  const config = readJsonc('.oxlintrc.json');
  assert.ok(
    Array.isArray(config.ignorePatterns) && config.ignorePatterns.includes('.github/**'),
    'repo-wide anti-slop gate must exclude .github/** in the shared config',
  );
});

test('shared anti-slop config stores no module-mocking exemption list', () => {
  const config = readJsonc('.oxlintrc.json');
  assert.equal(
    config.rules['anti-slop/no-module-mocking'],
    'error',
    'no-module-mocking must stay error repo-wide',
  );
  assert.equal(
    config.overrides,
    undefined,
    'no stored overrides/excludeFiles list',
  );
});

test('root lint delegates to the canonical frontend ESLint entrypoint', () => {
  const rootScripts = readJson('package.json').scripts;
  const frontendScripts = readJson('frontend/package.json').scripts;
  assert.equal(rootScripts.lint, 'pnpm --filter frontend run lint');
  assert.equal(rootScripts['lint:fix'], 'pnpm --filter frontend exec eslint . --fix');
  assert.equal(frontendScripts.lint, 'eslint .');
  assert.equal(rootScripts['lint:js'], undefined);
  assert.equal(rootScripts['lint:html'], undefined);
  const stagedLint = readFileSync(path.join(repoRoot, 'scripts/lint.sh'), 'utf8');
  assert.match(stagedLint, /pnpm run lint;/);
  assert.doesNotMatch(stagedLint, /app\/templates|static\/js|lint-js\.sh|lint:html/);
});

test('direct lint rejects substitutions on a former exempt path without a git checkout', t => {
  const dir = mkdtempSync(path.join(tmpdir(), 'oxlint-scope-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  cpSync(path.join(repoRoot, '.oxlintrc.json'), path.join(dir, '.oxlintrc.json'));
  cpSync(path.join(repoRoot, 'tools/oxlint'), path.join(dir, 'tools/oxlint'), { recursive: true });
  symlinkSync(path.join(repoRoot, 'node_modules'), path.join(dir, 'node_modules'), 'dir');
  mkdirSync(path.join(dir, 'frontend/src/unit'), { recursive: true });
  const file = path.join(dir, 'frontend/src/unit/setup.ts');
  const lint = () => spawnSync(path.join(repoRoot, 'node_modules/.bin/oxlint'), ['-c', '.oxlintrc.json', '.'], {
    cwd: dir, encoding: 'utf8',
  });
  writeFileSync(file, "import { vi } from 'vitest';\nexport const observe = vi.fn();\n");
  const clean = lint();
  assert.equal(clean.status, 0, clean.stderr + clean.stdout);
  for (const source of [
    "vi.mock('three')",
    "jest.doMock('three')",
    "import { vi as instrument } from 'vitest'; instrument['mock']('three')",
    "import { jest as framework } from '@jest/globals'; framework['unstable_mockModule']('three', () => ({}))",
  ]) {
    writeFileSync(file, source + '\n');
    const finding = lint();
    assert.equal(finding.status, 1, finding.stderr + finding.stdout);
    assert.match(finding.stderr + finding.stdout, /no-module-mocking/);
  }
});
