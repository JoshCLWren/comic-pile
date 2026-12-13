import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, rmSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';

import {
  applyFileRenames,
  baseIdentitiesAt,
  buildGeneratedConfig,
  chooseBaseRef,
  compareFindingMultisets,
  countModuleMockCalls,
  findFileRenames,
  findImportedMockAliases,
  headIdentitiesInWorktree,
  identityKey,
  isScannablePath,
  moduleMockingIdentities,
  parseJsonc,
} from './lint_anti_slop.mjs';

// Probe spellings are assembled at runtime so this file itself never
// contains a literal module-mocking call for the ratchet to count.
function callText(objectName, method) {
  return [objectName, method].join('.') + "('dep', () => ({}))";
}

function computedCallText(objectName, method) {
  return `${objectName}['${method}']('dep', () => ({}))`;
}

function specCallText(objectName, method, specifier) {
  return [objectName, method].join('.') + `('${specifier}', () => ({}))`;
}

test('counts the dot forms the no-module-mocking rule covers', () => {
  const text = [
    callText('vi', 'mock'),
    callText('jest', 'mock'),
    callText('vi', 'doMock'),
    callText('jest', 'unstable_mockModule'),
    callText('vi', 'mock'),
  ].join('\n');
  assert.equal(countModuleMockCalls(text), 5);
});

test('counts computed-string calls and ignores lookalikes', () => {
  const text = [
    computedCallText('vi', 'mock'),
    `${'vi'}.${'mocked'}(dep)`,
    `${'vi'}.${'fn'}()`,
    `${'something'}.${'mockReset'}()`,
    `${'vi'}.${'spyOn'}(obj, 'method')`,
  ].join('\n');
  assert.equal(countModuleMockCalls(text), 1);
});

test('counts calls through renamed vitest and jest imports only', () => {
  const text = [
    "import { vi as renamedVi } from 'vitest';",
    "import { jest as renamedJest } from '@jest/globals';",
    "import { vi as notFromFramework } from 'elsewhere';",
    callText('renamedVi', 'mock'),
    callText('renamedJest', 'doMock'),
    callText('notFromFramework', 'mock'),
  ].join('\n');
  assert.deepEqual(findImportedMockAliases(text).sort(), ['renamedJest', 'renamedVi']);
  // vi/jest themselves plus the two canonical aliases count; the
  // non-framework alias of the same local name does not get imported above,
  // and the text scanner still would not match it under its own name.
  assert.equal(countModuleMockCalls(text), 2);
});

test('swap inside one function fails multiset comparison even at equal count', () => {
  const inFunction = (calls) => `function suite() {\n${calls.join('\n')}\n}\n`;
  const baseText = inFunction([
    specCallText('vi', 'mock', 'dep-a'),
    specCallText('vi', 'mock', 'dep-b'),
    specCallText('vi', 'mock', 'dep-c'),
  ]);
  // Fix dep-c, introduce dep-d: same total count, different finding.
  const headText = inFunction([
    specCallText('vi', 'mock', 'dep-a'),
    specCallText('vi', 'mock', 'dep-b'),
    specCallText('vi', 'mock', 'dep-d'),
  ]);
  const comparison = compareFindingMultisets(
    moduleMockingIdentities(baseText, 'a.ts'),
    moduleMockingIdentities(headText, 'a.ts'),
  );
  assert.equal(comparison.added.length, 1);
  assert.equal(comparison.added[0].identity.specifier, 'dep-d');
  assert.deepEqual(
    {baseCount: comparison.added[0].baseCount, headCount: comparison.added[0].headCount},
    {baseCount: 0, headCount: 1},
  );
  assert.equal(comparison.removed.length, 1);
  assert.equal(comparison.removed[0].identity.specifier, 'dep-c');
});

test('pure line shift keeps every identity; duplicate addition fails', () => {
  const baseText = `${specCallText('vi', 'mock', 'dep-a')}\n${specCallText('vi', 'mock', 'dep-a')}\n`;
  const shiftedText = `\n\n\n${baseText}\n`;
  const baseIdentities = moduleMockingIdentities(baseText, 'a.ts');
  assert.equal(baseIdentities.length, 2);
  // Both calls share one discriminator; multiplicity is the identity count.
  assert.equal(new Set(baseIdentities.map((identity) => identity.discriminator)).size, 1);
  assert.deepEqual(
    moduleMockingIdentities(shiftedText, 'a.ts').map(identityKey).sort(),
    baseIdentities.map(identityKey).sort(),
  );
  assert.deepEqual(compareFindingMultisets(baseIdentities, moduleMockingIdentities(shiftedText, 'a.ts')), {
    added: [],
    removed: [],
  });
  const duplicated = compareFindingMultisets(
    baseIdentities,
    moduleMockingIdentities(`${baseText}${specCallText('vi', 'mock', 'dep-a')}\n`, 'a.ts'),
  );
  assert.equal(duplicated.added.length, 1);
  assert.deepEqual(
    {baseCount: duplicated.added[0].baseCount, headCount: duplicated.added[0].headCount},
    {baseCount: 2, headCount: 3},
  );
});

test('count-decrease swap across rules fails on the added identity', () => {
  const finding = (rule, discriminator) => ({
    rule,
    file: 'a.ts',
    anchor: 'function:suite',
    specifier: '',
    discriminator,
  });
  const base = [finding('rule/a', 'one'), finding('rule/a', 'one'), finding('rule/a', 'two')];
  const head = [finding('rule/a', 'one'), finding('rule/a', 'two'), finding('rule/b', 'three')];
  const comparison = compareFindingMultisets(base, head);
  assert.equal(comparison.added.length, 1);
  assert.equal(comparison.added[0].identity.rule, 'rule/b');
  assert.equal(comparison.removed.length, 1);
  assert.equal(comparison.removed[0].identity.rule, 'rule/a');
});

test('comment-only mentions produce no findings', () => {
  const commented = `// ${specCallText('vi', 'mock', 'dep-a')}\nexport const value = 1;\n`;
  assert.deepEqual(moduleMockingIdentities(commented, 'a.ts'), []);
});

test('generated config carries exactly the derived override', () => {
  const committed = {
    rules: {'anti-slop/no-module-mocking': 'error'},
    overrides: [
      {files: ['stale.ts'], rules: {'anti-slop/no-module-mocking': 'off'}},
      {files: ['other.ts'], rules: {'anti-slop/no-object-parameters': 'off'}},
    ],
  };
  const generated = buildGeneratedConfig(committed, ['legacy.ts']);
  assert.deepEqual(generated.overrides, [
    {files: ['other.ts'], rules: {'anti-slop/no-object-parameters': 'off'}},
    {files: ['legacy.ts'], rules: {'anti-slop/no-module-mocking': 'off'}},
  ]);
  assert.equal(generated.rules['anti-slop/no-module-mocking'], 'error');
  assert.deepEqual(committed.overrides[0].files, ['stale.ts'], 'input config is not mutated');
  assert.deepEqual(buildGeneratedConfig(committed, []).overrides, [
    {files: ['other.ts'], rules: {'anti-slop/no-object-parameters': 'off'}},
  ]);
  assert.equal(buildGeneratedConfig({rules: {}}, []).overrides, undefined);
});

test('parseJsonc strips comments but keeps slashes inside strings', () => {
  const parsed = parseJsonc('{\n// a comment\n"url": "https://example.invalid/x",\n"list": [1, 2,],\n}');
  assert.deepEqual(parsed, {url: 'https://example.invalid/x', list: [1, 2]});
});

test('base ref choice prefers explicit and env refs and skips zero shas', () => {
  const zeroSha = '0'.repeat(40);
  assert.equal(
    chooseBaseRef({explicitRef: 'flag', envRef: 'env', mergeBaseRef: 'mb', headRef: 'HEAD'}),
    'flag',
  );
  assert.equal(
    chooseBaseRef({explicitRef: '', envRef: 'env', mergeBaseRef: 'mb', headRef: 'HEAD'}),
    'env',
  );
  assert.equal(
    chooseBaseRef({explicitRef: zeroSha, envRef: '', mergeBaseRef: 'mb', headRef: 'HEAD'}),
    'mb',
  );
  assert.equal(chooseBaseRef({headRef: 'HEAD'}), 'HEAD');
});

test('scannable paths follow extensions and oxlint ignore patterns', () => {
  const ignore = ['tools/oxlint/anti-slop/**', 'frontend/src/generated/**'];
  assert.equal(isScannablePath('frontend/src/unit/a.test.tsx', ignore), true);
  assert.equal(isScannablePath('tools/oxlint/anti-slop/rules/x.ts', ignore), false);
  assert.equal(isScannablePath('frontend/src/generated/openapi.ts', ignore), false);
  assert.equal(isScannablePath('README.md', []), false);
  assert.equal(isScannablePath('.oxlintrc.json', []), false);
});

function gitIn(root, args) {
  return execFileSync('git', args, {cwd: root, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe']});
}

test('base-versus-worktree derivation needs no stored list, converted files pass', () => {
  const root = mkdtempSync(path.join(os.tmpdir(), 'lint-anti-slop-'));
  try {
    gitIn(root, ['init', '--quiet']);
    gitIn(root, ['config', 'user.email', 'test@example.invalid']);
    gitIn(root, ['config', 'user.name', 'Test']);
    writeFileSync(
      path.join(root, 'legacy.ts'),
      `${callText('vi', 'mock')}\n${callText('vi', 'mock')}\n${computedCallText('vi', 'doMock')}\n`,
    );
    writeFileSync(path.join(root, 'clean.ts'), 'export const value = 1;\n');
    gitIn(root, ['add', '.']);
    gitIn(root, ['commit', '--quiet', '-m', 'base']);
    const baseRef = gitIn(root, ['rev-parse', 'HEAD']).trim();

    const baseIdentities = baseIdentitiesAt(root, baseRef, []);
    assert.equal(baseIdentities.length, 3);
    assert.deepEqual([...new Set(baseIdentities.map((identity) => identity.file))], ['legacy.ts']);
    assert.deepEqual(headIdentitiesInWorktree(root, []), baseIdentities);

    // Pure addition: a newly mocking file in the worktree is a violation.
    writeFileSync(path.join(root, 'clean.ts'), `${callText('vi', 'mock')}\n`);
    let comparison = compareFindingMultisets(baseIdentities, headIdentitiesInWorktree(root, []));
    assert.equal(comparison.added.length, 1);
    assert.equal(comparison.added[0].identity.file, 'clean.ts');

    // Converting the legacy file passes with no list edit.
    writeFileSync(path.join(root, 'clean.ts'), 'export const value = 1;\n');
    writeFileSync(path.join(root, 'legacy.ts'), 'export const value = 2;\n');
    comparison = compareFindingMultisets(baseIdentities, headIdentitiesInWorktree(root, []));
    assert.deepEqual(comparison.added, []);
    assert.equal(comparison.removed.length, 2);

    // A whole-file rename keeps identities via git rename detection.
    writeFileSync(
      path.join(root, 'legacy.ts'),
      `${callText('vi', 'mock')}\n${callText('vi', 'mock')}\n${computedCallText('vi', 'doMock')}\n`,
    );
    gitIn(root, ['mv', 'legacy.ts', 'renamed.ts']);
    const renames = findFileRenames(root, baseRef);
    assert.equal(renames.get('legacy.ts'), 'renamed.ts');
    comparison = compareFindingMultisets(
      applyFileRenames(baseIdentities, renames),
      headIdentitiesInWorktree(root, []),
    );
    assert.deepEqual(comparison, {added: [], removed: []});
  } finally {
    rmSync(root, {recursive: true, force: true});
  }
});
