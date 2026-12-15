import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

import {
  assignShards,
  discoverTestFiles,
  loadBaseline,
  median,
  parseVitestLogDurations,
} from './vitest_shard_assignment.mjs';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const frontendRoot = path.join(repoRoot, 'frontend');
const baselinePath = path.join(repoRoot, 'scripts', 'vitest_shard_durations.json');

/** Stated balance tolerance: shard duration sums within 5% of their mean. */
const BALANCE_TOLERANCE = 0.05;

test('greedy assignment separates the two slowest files', () => {
  const durations = {
    'src/unit/a.test.tsx': 1000,
    'src/unit/b.test.tsx': 900,
    'src/unit/c.test.tsx': 100,
    'src/unit/d.test.tsx': 100,
    'src/unit/e.test.tsx': 100,
    'src/unit/f.test.tsx': 100,
  };
  const {shards} = assignShards(Object.keys(durations), durations, 3);
  const shardOf = file => shards.findIndex(shard => shard.includes(file));
  assert.notEqual(shardOf('src/unit/a.test.tsx'), shardOf('src/unit/b.test.tsx'));
});

test('assignment is deterministic across repeated calls and input order', () => {
  const durations = {'src/unit/a.test.tsx': 5, 'src/unit/b.test.tsx': 5, 'src/unit/c.test.tsx': 5};
  const forward = assignShards(Object.keys(durations), durations, 2);
  const reversed = assignShards(Object.keys(durations).reverse(), durations, 2);
  assert.deepEqual(forward, reversed);
  assert.deepEqual(assignShards(Object.keys(durations), durations, 2), forward);
});

test('files missing from the baseline get the median recorded duration', () => {
  assert.equal(median([100, 300, 200]), 200);
  const {weights} = assignShards(
    ['src/unit/known.test.ts', 'src/unit/new.test.ts'],
    {'src/unit/known.test.ts': 42},
    2,
  );
  assert.equal(weights.get('src/unit/new.test.ts'), 42);
});

test('duplicate input files are rejected instead of double-assigned', () => {
  assert.throws(
    () => assignShards(['src/unit/a.test.ts', 'src/unit/a.test.ts'], {}, 2),
    /duplicate test files/,
  );
});

test('log parsing reads per-file durations with ANSI escapes stripped', () => {
  const esc = '\x1b[32m';
  const literal = '^[[2m';
  const text = [
    `job\tSTEP\t2026-01-01 ${esc}✓${esc} src/unit/Foo.test.tsx ${literal}(3 tests)${literal} 1234ms`,
    `job\tSTEP\t2026-01-01 ${literal}✓${literal} src/unit/Bar.test.ts (1 test) 2.5s`,
    'stderr | src/unit/Foo.test.tsx > Foo > does a thing',
  ].join('\n');
  assert.deepEqual(parseVitestLogDurations(text), {
    'src/unit/Foo.test.tsx': 1234,
    'src/unit/Bar.test.ts': 2500,
  });
});

test('log parsing rejects a file recorded by two shard logs', () => {
  const line = '✓ src/unit/Foo.test.tsx (1 test) 10ms';
  assert.throws(() => parseVitestLogDurations(`${line}\n${line}`), /multiple shard logs/);
});

test('discovery mirrors the include patterns in vitest.config.ts', () => {
  const config = fs.readFileSync(path.join(frontendRoot, 'vitest.config.ts'), 'utf8');
  assert.ok(config.includes("'src/unit/**/*.{test,spec}.{ts,tsx}'"));
  assert.ok(config.includes("'src/test/network-budget/**/*.test.{ts,tsx}'"));
  const files = discoverTestFiles(frontendRoot);
  assert.ok(files.length > 0);
  assert.ok(files.every(f => f.startsWith('src/unit/') || f.startsWith('src/test/network-budget/')));
  assert.ok(files.includes('src/unit/cbl-browser-grammar.spec.ts'));
  assert.ok(!files.includes('src/test/network-budget/auth-public.spec.ts'));
});

test('every discovered file is assigned to exactly one shard', () => {
  const files = discoverTestFiles(frontendRoot);
  const baseline = loadBaseline(baselinePath);
  const {shards} = assignShards(files, baseline.durations_ms, 3);
  const flattened = shards.flat();
  assert.equal(new Set(flattened).size, flattened.length, 'no file assigned twice');
  assert.deepEqual([...flattened].sort(), files, 'no file dropped or invented');
});

test('substring-colliding files are never split across shards (vitest filter safety)', () => {
  // Vitest positional filters match by substring (`testFile.includes(filter)`),
  // so if `Foo.test.ts` and `Foo.test.tsx` landed on different shards, the
  // `.ts` filter would also select the `.tsx` file and it would run twice.
  const durations = {
    'src/unit/Foo.test.ts': 1000,
    'src/unit/Foo.test.tsx': 900,
    'src/unit/Bar.test.ts': 500,
    'src/unit/Baz.test.ts': 400,
  };
  const synthetic = assignShards(Object.keys(durations), durations, 3);
  const syntheticShardOf = file => synthetic.shards.findIndex(s => s.includes(file));
  assert.equal(syntheticShardOf('src/unit/Foo.test.ts'), syntheticShardOf('src/unit/Foo.test.tsx'));

  const files = discoverTestFiles(frontendRoot);
  const baseline = loadBaseline(baselinePath);
  const {shards} = assignShards(files, baseline.durations_ms, 3);
  const shardOf = new Map(shards.flatMap((shard, i) => shard.map(f => [f, i])));
  const lowered = files.map(f => f.toLowerCase());
  for (let i = 0; i < files.length; i++) {
    for (let j = i + 1; j < files.length; j++) {
      if (lowered[i].includes(lowered[j]) || lowered[j].includes(lowered[i])) {
        assert.equal(shardOf.get(files[i]), shardOf.get(files[j]),
          `${files[i]} and ${files[j]} collide under substring filtering but split across shards`);
      }
    }
  }
});

test('shard duration sums on the checked-in baseline balance within 5%', () => {
  const files = discoverTestFiles(frontendRoot);
  const baseline = loadBaseline(baselinePath);
  const {sumsMs} = assignShards(files, baseline.durations_ms, 3);
  const mean = sumsMs.reduce((a, b) => a + b, 0) / sumsMs.length;
  const spread = (Math.max(...sumsMs) - Math.min(...sumsMs)) / mean;
  assert.ok(
    spread <= BALANCE_TOLERANCE,
    `shard sums ${sumsMs.join('/')} spread ${spread.toFixed(4)} > ${BALANCE_TOLERANCE}`,
  );
});

test('CLI prints each shard file list and the three lists partition discovery', () => {
  const script = path.join(repoRoot, 'scripts', 'vitest_shard_assignment.mjs');
  const listed = [];
  for (const shard of [1, 2, 3]) {
    const out = execFileSync(
      process.execPath,
      [script, '--shard', String(shard), '--shard-count', '3'],
      {encoding: 'utf8', cwd: repoRoot},
    );
    const files = out.split('\n').filter(Boolean);
    assert.ok(files.length > 0);
    listed.push(...files);
  }
  assert.equal(new Set(listed).size, listed.length);
  assert.deepEqual([...listed].sort(), discoverTestFiles(frontendRoot));
});
