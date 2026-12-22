import assert from 'node:assert/strict';
import {execFileSync, spawnSync} from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {test} from 'node:test';
import {fileURLToPath} from 'node:url';

import {
  assignShards,
  assertLogDurationsMatchDiscovery,
  assertMeasuredCoverage,
  discoverTestFiles,
  findStrayVitestFiles,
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

test('an unmeasured suite at 90% coverage receives the median weight and is assigned once', () => {
  assert.equal(median([100, 300, 200]), 200);
  const files = Array.from({length: 10}, (_, i) => `src/unit/suite-${i}.test.ts`);
  const measured = Object.fromEntries(files.slice(0, 9).map((file, i) => [file, (i + 1) * 100]));
  assert.equal(assertMeasuredCoverage(files, measured), 9);
  const {shards, weights} = assignShards(files, measured, 3);
  assert.equal(weights.get(files[9]), 500);
  assert.deepEqual(shards.flat().sort(), files, 'each suite is assigned exactly once');

  assert.throws(() => assertLogDurationsMatchDiscovery(measured, files), /missing=1 extra=0/);
  delete measured[files[8]];
  assert.throws(() => assertMeasuredCoverage(files, measured), /only 8\/10 .*minimum 9 at 0\.9 coverage/);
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

test('log parsing reads project-prefixed and skipped-test lines from multi-project runs', () => {
  const text = [
    '✓ vmthreads src/unit/Foo.test.tsx (3 tests) 1234ms',
    '✓ forks-isolated src/unit/Bar.test.ts (5 tests | 2 skipped) 2.5s',
    '✓ vmthreads src/unit/NoSuchFile.test.tsx (1 test) 10ms',
  ].join('\n');
  assert.deepEqual(parseVitestLogDurations(text.slice(0, text.lastIndexOf('\n'))), {
    'src/unit/Foo.test.tsx': 1234,
    'src/unit/Bar.test.ts': 2500,
  });
});

test('regenerating the baseline from a multi-project shard log measures every discovered file', () => {
  const files = discoverTestFiles(frontendRoot);
  const slowest = files[0];
  // The default reporter prefixes every line with the project name once
  // vitest.config.ts declares projects (vmthreads + forks-isolated), so an
  // unprefixed-only parser drops all of them and update mode then fails with
  // "only N/M discovered files have measured durations".
  const log = files
    .map(file => `✓ ${file === slowest ? 'forks-isolated' : 'vmthreads'} ${file} (1 test) ${file === slowest ? 4321 : 100}ms`)
    .join('\n');
  const parsed = parseVitestLogDurations(log);
  assert.equal(Object.keys(parsed).length, files.length);
  assert.equal(parsed[slowest], 4321);
  assert.equal(assertMeasuredCoverage(files, parsed), files.length);
  assert.doesNotThrow(() => assertLogDurationsMatchDiscovery(parsed, files));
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

test('no file outside the discovery roots imports vitest', () => {
  assert.deepEqual(findStrayVitestFiles(frontendRoot), []);
});

test('the stray check flags a vitest file outside the roots and skips root helpers', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'stray-vitest-'));
  t.after(() => fs.rmSync(root, {recursive: true, force: true}));
  const write = (rel, body) => {
    fs.mkdirSync(path.dirname(path.join(root, rel)), {recursive: true});
    fs.writeFileSync(path.join(root, rel), body);
  };
  const vitest = "import { expect, it } from 'vitest'\n";
  write('src/unit/a.test.ts', vitest);
  write('src/unit/fixture.ts', "import { vi } from 'vitest'\n");
  write('src/test/network-budget/b.test.ts', vitest);
  write('src/test/stray.test.ts', vitest);
  write('src/lib/plain.ts', "export const x = 1\n");
  assert.deepEqual(findStrayVitestFiles(root), ['src/test/stray.test.ts']);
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

test('measured-coverage guard rejects empty and near-empty baselines', () => {
  // Without this guard an empty baseline would pass the balance assertion
  // below: every file falls back to the same weight and the shards come
  // out count-equal. The guard requires >=90% of discovered files measured.
  const files = discoverTestFiles(frontendRoot);
  assert.throws(() => assertMeasuredCoverage(files, {}), /only 0\/\d+ discovered files/);
  const half = Object.fromEntries(
    files.slice(0, Math.floor(files.length / 2)).map(f => [f, 100]),
  );
  assert.throws(() => assertMeasuredCoverage(files, half), /minimum \d+ at 0\.9 coverage/);
  assert.throws(() => assertLogDurationsMatchDiscovery({}, files), /zero durations/);
});

test('shard duration sums on the checked-in baseline balance within 5%', () => {
  const files = discoverTestFiles(frontendRoot);
  const baseline = loadBaseline(baselinePath);
  // Fail before balancing if the baseline is empty/near-empty: count-equal
  // fallback weights would otherwise pass the spread assertion silently.
  assertMeasuredCoverage(files, baseline.durations_ms);
  const {sumsMs} = assignShards(files, baseline.durations_ms, 3);
  const mean = sumsMs.reduce((a, b) => a + b, 0) / sumsMs.length;
  const spread = (Math.max(...sumsMs) - Math.min(...sumsMs)) / mean;
  assert.ok(
    spread <= BALANCE_TOLERANCE,
    `shard sums ${sumsMs.join('/')} spread ${spread.toFixed(4)} > ${BALANCE_TOLERANCE}`,
  );
});

function runUpdateBaseline(t, logContents) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'vitest-shard-update-'));
  t.after(() => fs.rmSync(dir, {recursive: true, force: true}));
  const baselineFile = path.join(dir, 'baseline.json');
  const sentinel = 'sentinel-baseline-bytes\n';
  fs.writeFileSync(baselineFile, sentinel);
  const logFiles = logContents.map((contents, i) => {
    const logFile = path.join(dir, `shard-${i + 1}.log`);
    fs.writeFileSync(logFile, contents);
    return logFile;
  });
  const script = path.join(repoRoot, 'scripts', 'vitest_shard_assignment.mjs');
  const result = spawnSync(
    process.execPath,
    [script, '--update-baseline', '--baseline', baselineFile, '--source', 'test fixture', '--logs', ...logFiles],
    {encoding: 'utf8', cwd: repoRoot},
  );
  return {result, baselineFile, sentinel};
}

test('update mode with empty logs fails and leaves the baseline untouched', t => {
  const {result, baselineFile, sentinel} = runUpdateBaseline(t, ['no durations in this log\n']);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /zero durations/);
  assert.equal(fs.readFileSync(baselineFile, 'utf8'), sentinel);
});

test('update mode with mismatched logs fails and leaves the baseline untouched', t => {
  const files = discoverTestFiles(frontendRoot);
  const log = [
    `✓ ${files[0]} (1 test) 10ms`,
    '✓ src/unit/NoSuchFile.test.tsx (1 test) 10ms',
    '',
  ].join('\n');
  const {result, baselineFile, sentinel} = runUpdateBaseline(t, [log]);
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /missing=\d+ extra=1/);
  assert.equal(fs.readFileSync(baselineFile, 'utf8'), sentinel);
});

test('update mode with a log set matching discovery rewrites the baseline', t => {
  const files = discoverTestFiles(frontendRoot);
  const log = `${files.map(f => `✓ ${f} (1 test) 10ms`).join('\n')}\n`;
  const {result, baselineFile} = runUpdateBaseline(t, [log]);
  assert.equal(result.status, 0, result.stderr);
  const written = JSON.parse(fs.readFileSync(baselineFile, 'utf8'));
  assert.equal(Object.keys(written.durations_ms).length, files.length);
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
