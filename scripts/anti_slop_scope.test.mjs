import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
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
    'node scripts/lint_anti_slop.mjs',
    'root lint:anti-slop must run the diff-ratchet wrapper, which lints the whole repository via a generated config',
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
    'no-module-mocking must stay error repo-wide; the wrapper derives its legacy exemptions from the base tree',
  );
  assert.equal(
    config.overrides,
    undefined,
    'no stored overrides/excludeFiles list: scripts/lint_anti_slop.mjs generates the base-derived override',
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
