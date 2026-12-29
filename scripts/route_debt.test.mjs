import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

import {deriveAipBaseline, deriveDispositions} from './route_debt.mjs';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const fragmentsRoot = path.join(repoRoot, 'docs/api/route-fragments');
const aipPresplit = path.join(repoRoot, 'tests/fixtures/route-debt-aip-presplit.json');
const dispositionsPresplit = path.join(
  repoRoot,
  'tests/fixtures/route-debt-dispositions-presplit.json',
);

function readJson(file) {
  return JSON.parse(readFileSync(file, 'utf8'));
}

function sortedAip(entries) {
  return [...entries].sort((left, right) =>
    `${left.path} ${left.method}`.localeCompare(`${right.path} ${right.method}`));
}

function sortedDispositions(value) {
  return {
    families: [...value.families].sort((left, right) =>
      left.prefix.localeCompare(right.prefix)),
    overrides: Object.fromEntries(
      Object.entries(value.overrides).sort(([left], [right]) => left.localeCompare(right)),
    ),
    retired_cross_references: [...value.retired_cross_references].sort((left, right) =>
      `${left.path} ${left.method}`.localeCompare(`${right.path} ${right.method}`)),
    known_unowned_baseline: [...value.known_unowned_baseline].sort(),
    known_stale_callers: [...value.known_stale_callers].sort((left, right) =>
      `${left.path} ${left.method}`.localeCompare(`${right.path} ${right.method}`)),
  };
}

function git(root, ...args) {
  return execFileSync('git', args, {
    cwd: root,
    encoding: 'utf8',
    stdio: ['ignore', 'pipe', 'pipe'],
  });
}

function writeJson(file, value) {
  writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
}

// The fixture excludes stale entries for routes main has since retired
// (including the four reconciliation routes retired by #7001) and includes
// the four abandonment operations recorded as shape debt, so this proves
// equivalence for the still-live debt, not byte-exact equality with the
// original baseline file.
test('derived AIP debt matches the pre-split fixture for still-live entries', () => {
  const expected = readJson(aipPresplit);
  const derived = deriveAipBaseline(repoRoot);
  assert.deepEqual(sortedAip(derived.entries), sortedAip(expected.entries));
});

test('derived v1 dispositions match the pre-split standalone baseline exactly', () => {
  const expected = readJson(dispositionsPresplit);
  const derived = deriveDispositions(repoRoot);
  assert.deepEqual(sortedDispositions(derived), sortedDispositions(expected));
});

test('derived families are longest-prefix first so first-match dispositions match the pre-split baseline', () => {
  const expected = readJson(dispositionsPresplit);
  const derived = deriveDispositions(repoRoot);
  const firstMatch = (families, routePath) =>
    families.find(family => routePath.startsWith(family.prefix)) ?? null;
  const dispositionOf = family => family && {
    prefix: family.prefix,
    owner_issue: family.owner_issue,
    replacement: family.replacement,
  };
  // Order invariant: no umbrella prefix may precede a longer family nested
  // under it, because the census resolves dispositions first-match.
  derived.families.forEach((family, index) => {
    for (const later of derived.families.slice(index + 1)) {
      assert.ok(
        !(later.prefix.startsWith(family.prefix) && later.prefix.length > family.prefix.length),
        `${later.prefix} must precede its umbrella ${family.prefix}`,
      );
    }
  });
  // Every pre-split family prefix, taken as a route, must resolve to the
  // same first-match disposition after the fold into fragments.
  for (const family of expected.families) {
    assert.deepEqual(
      dispositionOf(firstMatch(derived.families, family.prefix)),
      dispositionOf(firstMatch(expected.families, family.prefix)),
      family.prefix,
    );
  }
  // Concrete regression: the retired dependency-order-check route now
  // resolves to the /api/v1/threads umbrella (it is no longer a live
  // family after #6766 retired the remaining v1 thread mounts).
  assert.deepEqual(
    dispositionOf(firstMatch(derived.families, '/api/v1/threads/{thread_id}/dependency-order-check')),
    {
      prefix: '/api/v1/threads',
      owner_issue: 4832,
      replacement: 'GET|POST|PATCH|DELETE /api/v2/threads[/{thread_id}]',
    },
  );
});

test('standalone route debt baselines are eliminated', () => {
  assert.equal(existsSync(path.join(repoRoot, 'docs/api/v2-aip-shapes-baseline.json')), false);
  assert.equal(existsSync(path.join(repoRoot, 'docs/api/v1-route-dispositions.json')), false);
});

test('conflicting stale-caller redeclarations fail instead of keeping the first', () => {
  const root = mkdtempSync(path.join(os.tmpdir(), 'route-debt-callers-'));
  try {
    const fragmentDir = path.join(root, 'docs/api/route-fragments');
    mkdirSync(fragmentDir, {recursive: true});
    const caller = {
      method: 'GET',
      path: '/api/v1/legacy-read',
      owner_issue: 5708,
      notes: 'owned by the sessions migration',
    };
    writeJson(path.join(fragmentDir, 'a.json'), {
      v1_dispositions: {known_stale_callers: [caller]},
    });
    writeJson(path.join(fragmentDir, 'b.json'), {
      v1_dispositions: {known_stale_callers: [{...caller, owner_issue: 4343}]},
    });
    assert.throws(
      () => deriveDispositions(root),
      /conflicting duplicate known_stale_caller GET \/api\/v1\/legacy-read/,
    );
    writeJson(path.join(fragmentDir, 'b.json'), {
      v1_dispositions: {known_stale_callers: [caller]},
    });
    assert.equal(deriveDispositions(root).known_stale_callers.length, 1);
  } finally {
    rmSync(root, {recursive: true, force: true});
  }
});

test('two branches resolving debt in different families merge without manual resolution', () => {
  const root = mkdtempSync(path.join(os.tmpdir(), 'route-debt-merge-'));
  try {
    const fragmentDir = path.join(root, 'docs/api/route-fragments');
    mkdirSync(fragmentDir, {recursive: true});
    const authPath = path.join(fragmentDir, 'auth.json');
    const rollPath = path.join(fragmentDir, 'roll.json');
    const auth = readJson(path.join(fragmentsRoot, 'auth.json'));
    const roll = readJson(path.join(fragmentsRoot, 'roll.json'));
    writeJson(authPath, auth);
    writeJson(rollPath, roll);
    git(root, 'init', '-q', '-b', 'main');
    git(root, 'config', 'user.email', 'factory@example.invalid');
    git(root, 'config', 'user.name', 'Factory');
    git(root, 'add', '.');
    git(root, 'commit', '-qm', 'base debt');
    const baseAip = deriveAipBaseline(root).entries.length;
    const baseRetired = deriveDispositions(root).retired_cross_references.length;

    git(root, 'checkout', '-q', '-b', 'resolve-auth');
    auth.aip_shapes_baseline.pop();
    writeJson(authPath, auth);
    git(root, 'commit', '-qam', 'resolve one auth AIP debt');

    git(root, 'checkout', '-q', 'main');
    git(root, 'checkout', '-q', '-b', 'resolve-roll');
    roll.v1_dispositions.retired_cross_references.pop();
    writeJson(rollPath, roll);
    git(root, 'commit', '-qam', 'resolve one roll disposition');

    git(root, 'checkout', '-q', 'resolve-auth');
    git(root, 'merge', '--no-edit', '-q', 'resolve-roll');

    assert.equal(git(root, 'diff', '--name-only', '--diff-filter=U').trim(), '');
    assert.equal(deriveAipBaseline(root).entries.length, baseAip - 1);
    assert.equal(
      deriveDispositions(root).retired_cross_references.length,
      baseRetired - 1,
    );
  } finally {
    rmSync(root, {recursive: true, force: true});
  }
});
