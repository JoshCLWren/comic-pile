#!/usr/bin/env node
/**
 * Duration-aware vitest shard assignment for CI.
 *
 * `vitest --shard=N/3` splits the test files equally by count (in glob
 * order), so shard wall times diverge when per-file durations vary: in CI
 * run 49507344285 the three shards held 187 files each but their recorded
 * per-file durations summed to 84.1s / 165.6s / 119.0s (the two slowest
 * files, ~21s each, landed on the same shard). This script instead assigns
 * files with the deterministic longest-processing-time (LPT) greedy rule
 * over the checked-in duration baseline (scripts/vitest_shard_durations.json):
 * files are considered from slowest to fastest (ties broken by path) and
 * each is placed on the currently lightest shard (ties broken by shard
 * index). Discovery is the source of truth, so every discovered test file
 * lands in exactly one shard; files missing from the baseline (new or
 * renamed suites) get the median recorded duration and stale baseline
 * entries for deleted files are ignored. Files whose paths collide under
 * vitest's substring filename filter (e.g. `Foo.test.ts` also matches
 * `Foo.test.tsx`) are assigned as one group so they can never be split
 * across shards and double-run.
 *
 * Regenerating the baseline: after a successful main CI run, download the
 * three frontend-unit-test-shards job logs, e.g.
 *   gh run view --job <job-id> --log > shard-1.log   (per shard)
 * then run
 *   node scripts/vitest_shard_assignment.mjs --update-baseline \
 *     --source "CI run <run-id> (<sha>)" --logs shard-1.log shard-2.log shard-3.log
 * which parses the default reporter's per-file duration lines and rewrites
 * the baseline in sorted order. Update mode is fail-closed: it rejects
 * empty logs and any log whose file set does not exactly match the
 * discovered test files (missing/extra counts in the error), and only
 * replaces the baseline via a same-directory temp file + rename after
 * validation passes, so a bad regeneration can never truncate a good
 * baseline. Commit the refreshed baseline with the change that observed
 * the drift.
 *
 * Usage (assignment mode, one file per line on stdout, summary on stderr):
 *   node scripts/vitest_shard_assignment.mjs --shard 1 --shard-count 3
 */
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import {fileURLToPath} from 'node:url';

export const BASELINE_RELATIVE_PATH = 'scripts/vitest_shard_durations.json';
const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/**
 * Test discovery roots, mirroring the `include` patterns in
 * frontend/vitest.config.ts. The unit suite in scripts/ asserts the config
 * still contains those patterns so the two cannot silently drift apart.
 */
const DISCOVERY_ROOTS = [
  {dir: 'src/unit', pattern: /\.(test|spec)\.(ts|tsx)$/},
  {dir: 'src/test/network-budget', pattern: /\.test\.(ts|tsx)$/},
];

function collectFiles(dir, pattern, out) {
  for (const entry of fs.readdirSync(dir, {withFileTypes: true})) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      collectFiles(full, pattern, out);
    } else if (entry.isFile() && pattern.test(entry.name)) {
      out.push(full);
    }
  }
}

/**
 * Discover every vitest test file under `frontendRoot` (the frontend/
 * directory), as sorted paths relative to it with forward slashes, e.g.
 * `src/unit/Foo.test.tsx`. This mirrors the vitest.config.ts include list;
 * note src/test/network-budget spec files are Playwright suites that
 * vitest excludes, so they are not discovered here either.
 */
export function discoverTestFiles(frontendRoot) {
  const found = [];
  for (const {dir, pattern} of DISCOVERY_ROOTS) {
    const collected = [];
    collectFiles(path.join(frontendRoot, dir), pattern, collected);
    for (const full of collected) {
      found.push(path.relative(frontendRoot, full).split(path.sep).join('/'));
    }
  }
  return found.sort();
}

const VITEST_IMPORT = /from\s+['"]vitest['"]/;

/**
 * Find files under `frontendRoot`/src that import from `vitest` but sit
 * outside every discovery root folder, as sorted paths relative to
 * `frontendRoot`. Vitest never collects such a file, so its tests run in no
 * job (#7445 SUGGESTION-7). Folders, not file patterns, decide this, because
 * helpers inside a root (for example a fixture) import `vitest` too.
 */
export function findStrayVitestFiles(frontendRoot) {
  const sources = [];
  collectFiles(path.join(frontendRoot, 'src'), /\.(ts|tsx)$/, sources);
  const roots = DISCOVERY_ROOTS.map(({dir}) => `${dir}/`);
  const stray = [];
  for (const full of sources) {
    const rel = path.relative(frontendRoot, full).split(path.sep).join('/');
    if (roots.some(root => rel.startsWith(root))) continue;
    if (VITEST_IMPORT.test(fs.readFileSync(full, 'utf8'))) stray.push(rel);
  }
  return stray.sort();
}

export function median(values) {
  if (!values.length) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
}

/**
 * Effective duration weight for a file: its recorded baseline duration, or
 * `defaultDurationMs` when the file is not in the baseline yet.
 */
export function effectiveDurations(files, durationsMs, defaultDurationMs) {
  const weights = new Map();
  for (const file of files) {
    weights.set(file, durationsMs[file] ?? defaultDurationMs);
  }
  return weights;
}

/**
 * Group files that must shard together: two distinct paths collide when
 * one (lowercased) is a substring of the other, because vitest positional
 * filters match by substring, so the shorter filter would also select the
 * longer file. Collision is transitive (union-find over colliding pairs).
 */
export function collisionGroups(files) {
  const parent = files.map((_, i) => i);
  const find = i => (parent[i] === i ? i : (parent[i] = find(parent[i])));
  const lowered = files.map(f => f.toLowerCase());
  for (let i = 0; i < files.length; i++) {
    for (let j = i + 1; j < files.length; j++) {
      if (lowered[i].includes(lowered[j]) || lowered[j].includes(lowered[i])) {
        parent[find(i)] = find(j);
      }
    }
  }
  const groups = new Map();
  files.forEach((file, i) => {
    const root = find(i);
    if (!groups.has(root)) groups.set(root, []);
    groups.get(root).push(file);
  });
  return [...groups.values()];
}

/**
 * Assign files to `shardCount` shards by the deterministic LPT rule over
 * collision groups (see collisionGroups). Returns each shard's files
 * sorted lexicographically (stable command lines regardless of assignment
 * order) plus the summed effective duration per shard. Throws on duplicate
 * input files, which would break the exactly-one-shard contract.
 */
export function assignShards(files, durationsMs, shardCount, defaultDurationMs) {
  if (!Number.isInteger(shardCount) || shardCount < 1) {
    throw new Error(`shard count must be a positive integer, got ${shardCount}`);
  }
  if (new Set(files).size !== files.length) {
    const seen = new Set();
    const dupes = files.filter(f => (seen.has(f) ? true : (seen.add(f), false)));
    throw new Error(`duplicate test files cannot be sharded: ${dupes.join(', ')}`);
  }
  const known = files.filter(f => durationsMs[f] !== undefined).map(f => durationsMs[f]);
  const fallback = defaultDurationMs ?? median(known) ?? 0;
  const weights = effectiveDurations(files, durationsMs, fallback || 1);
  const groups = collisionGroups(files).map(members => ({
    members,
    total: members.reduce((sum, f) => sum + weights.get(f), 0),
    tiebreak: [...members].sort()[0],
  }));
  groups.sort((a, b) => {
    const byDuration = b.total - a.total;
    return byDuration !== 0 ? byDuration : (a.tiebreak < b.tiebreak ? -1 : 1);
  });
  const shards = Array.from({length: shardCount}, () => []);
  const sumsMs = new Array(shardCount).fill(0);
  for (const group of groups) {
    let lightest = 0;
    for (let i = 1; i < shardCount; i++) {
      if (sumsMs[i] < sumsMs[lightest]) lightest = i;
    }
    shards[lightest].push(...group.members);
    sumsMs[lightest] += group.total;
  }
  for (const shard of shards) shard.sort();
  return {shards, sumsMs, weights};
}

/** Whether a value parsed from JSON is a plain object (boundary decoder idiom). */
function isPlainObject(value) {
  return value !== null && Object.prototype.toString.call(value) === '[object Object]';
}

/**
 * Decode the parsed baseline JSON into its validated durations map.
 * All shape checks live here at the I/O boundary; callers branch only on
 * the returned domain object.
 */
function parseBaselineDurations(parsed, baselinePath) {
  const durationsMs = isPlainObject(parsed) ? parsed.durations_ms : undefined;
  if (!isPlainObject(durationsMs)) {
    throw new Error(`${baselinePath}: missing durations_ms object`);
  }
  if (!Object.keys(durationsMs).length) {
    throw new Error(`${baselinePath}: durations_ms is empty; regenerate it with --update-baseline`);
  }
  for (const [file, value] of Object.entries(durationsMs)) {
    if (!Number.isFinite(value) || value <= 0) {
      throw new Error(`${baselinePath}: duration for ${file} must be a positive number`);
    }
  }
  return durationsMs;
}

/** Load and validate the checked-in duration baseline JSON. */
export function loadBaseline(baselinePath) {
  const parsed = JSON.parse(fs.readFileSync(baselinePath, 'utf8'));
  parseBaselineDurations(parsed, baselinePath);
  return parsed;
}

const ANSI = /(?:\x1b|\^\[)\[[0-9;]*m/g;
// Vitest prints the project name before the path when projects are configured,
// and "| N skipped" inside the parentheses when a file has skipped tests.
const PER_FILE_LINE = /✓\s+(?:\S+\s+)?(src\/\S+\.(?:test|spec)\.[tj]sx?)\s+\(\d+ tests?(?:\s+\|\s+[^)]*)?\)\s+(\d+(?:\.\d+)?)(ms|s)\b/;

/**
 * Parse per-file durations (ms) from vitest default-reporter CI logs.
 * Accepts raw logs (ANSI escapes) and `gh run view --log` output (literal
 * `^[` sequences and timestamp/job prefixes). Throws if a file appears in
 * more than one shard log, which would mean the logs overlap.
 */
export function parseVitestLogDurations(text) {
  const durations = {};
  for (const rawLine of text.split(/\r?\n/)) {
    const line = rawLine.replace(ANSI, '');
    const match = PER_FILE_LINE.exec(line);
    if (!match) continue;
    const [, file, amount, unit] = match;
    if (file in durations) {
      throw new Error(`file ${file} appears in multiple shard logs`);
    }
    durations[file] = Math.round(parseFloat(amount) * (unit === 's' ? 1000 : 1));
  }
  return durations;
}

/**
 * Validate durations parsed from CI logs against the discovered test file
 * set before they may replace the checked-in baseline. The sets must match
 * exactly: zero durations, files missing from the logs, and files in the
 * logs that discovery no longer finds are all fatal, so an empty or
 * unrelated log can never degrade the baseline into count-equal fallback
 * weights. Throws with missing/extra counts; writes nothing itself.
 */
export function assertLogDurationsMatchDiscovery(durationsMs, discoveredFiles) {
  const logged = Object.keys(durationsMs);
  if (!logged.length) {
    throw new Error(
      'no parseable per-file durations in the supplied logs (zero durations); baseline not written',
    );
  }
  const loggedSet = new Set(logged);
  const discoveredSet = new Set(discoveredFiles);
  const missing = discoveredFiles.filter(f => !loggedSet.has(f));
  const extra = logged.filter(f => !discoveredSet.has(f));
  if (missing.length || extra.length) {
    throw new Error(
      `log file set does not match discovered test files: missing=${missing.length} extra=${extra.length}`
      + ` (first missing: ${missing[0] ?? 'none'}; first extra: ${extra[0] ?? 'none'}); baseline not written`,
    );
  }
}

/**
 * Require at least `minFraction` of discovered files to carry a measured
 * baseline duration. Guards the balance assertion against an empty or
 * near-empty baseline silently passing as count-equal (all-fallback)
 * weights. Throws naming the measured/discovered counts.
 */
export function assertMeasuredCoverage(files, durationsMs, minFraction = 0.9) {
  const known = files.filter(f => durationsMs[f] !== undefined).length;
  const required = Math.ceil(files.length * minFraction);
  if (!files.length || known < required) {
    throw new Error(
      `only ${known}/${files.length} discovered files have measured durations (minimum ${required} at ${minFraction} coverage); `
      + 'regenerate the baseline with --update-baseline',
    );
  }
  return known;
}

/** Write `contents` to `filePath` atomically via a same-directory temp file + rename. */
export function writeFileAtomic(filePath, contents) {
  const tempPath = `${filePath}.tmp-${process.pid}`;
  try {
    fs.writeFileSync(tempPath, contents);
    fs.renameSync(tempPath, filePath);
  } catch (error) {
    try {
      fs.unlinkSync(tempPath);
    } catch {
      // Temp file may not exist if the write itself failed.
    }
    throw error;
  }
}

function parseArgs(argv) {
  const args = {logs: []};
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === '--update-baseline') args.updateBaseline = true;
    else if (arg === '--shard') args.shard = Number(argv[++i]);
    else if (arg === '--shard-count') args.shardCount = Number(argv[++i]);
    else if (arg === '--baseline') args.baseline = argv[++i];
    else if (arg === '--source') args.source = argv[++i];
    else if (arg === '--logs') {
      while (i + 1 < argv.length && !argv[i + 1].startsWith('--')) args.logs.push(argv[++i]);
    } else {
      throw new Error(`unknown argument: ${arg}`);
    }
  }
  return args;
}

function main(argv) {
  const args = parseArgs(argv);
  const baselinePath = path.resolve(REPO_ROOT, args.baseline ?? BASELINE_RELATIVE_PATH);
  if (args.updateBaseline) {
    if (!args.logs.length) throw new Error('--update-baseline requires --logs <file...>');
    const durationsMs = {};
    for (const logPath of args.logs) {
      const parsed = parseVitestLogDurations(fs.readFileSync(logPath, 'utf8'));
      for (const [file, value] of Object.entries(parsed)) {
        if (file in durationsMs) throw new Error(`file ${file} appears in multiple shard logs`);
        durationsMs[file] = value;
      }
    }
    // Validate before touching the existing baseline: empty or mismatched
    // logs fail here and leave the checked-in file byte-identical.
    assertLogDurationsMatchDiscovery(
      durationsMs,
      discoverTestFiles(path.join(REPO_ROOT, 'frontend')),
    );
    const sorted = Object.fromEntries(Object.entries(durationsMs).sort(([a], [b]) => (a < b ? -1 : 1)));
    const baseline = {
      source: args.source ?? 'recorded vitest durations (see header of scripts/vitest_shard_assignment.mjs)',
      unit: 'milliseconds per test file (vitest default-reporter per-file duration)',
      durations_ms: sorted,
    };
    writeFileAtomic(baselinePath, `${JSON.stringify(baseline, null, 2)}\n`);
    process.stdout.write(`wrote ${Object.keys(sorted).length} durations to ${baselinePath}\n`);
    return;
  }
  const shardCount = args.shardCount ?? 3;
  if (!Number.isInteger(args.shard) || args.shard < 1 || args.shard > shardCount) {
    throw new Error(`--shard must be between 1 and --shard-count (${shardCount})`);
  }
  const frontendRoot = path.join(REPO_ROOT, 'frontend');
  const files = discoverTestFiles(frontendRoot);
  if (!files.length) throw new Error('no test files discovered under frontend/');
  const baseline = loadBaseline(baselinePath);
  assertMeasuredCoverage(files, baseline.durations_ms);
  const {shards, sumsMs} = assignShards(files, baseline.durations_ms, shardCount);
  const mine = shards[args.shard - 1];
  if (!mine.length) throw new Error(`shard ${args.shard}/${shardCount} would be empty`);
  const unknown = files.filter(f => baseline.durations_ms[f] === undefined).length;
  process.stderr.write(
    `vitest-shard ${args.shard}/${shardCount}: files=${mine.length} `
    + `predicted_ms=${sumsMs[args.shard - 1]} all_sums_ms=${sumsMs.join('/')} `
    + `discovered=${files.length} unknown_durations=${unknown}\n`,
  );
  process.stdout.write(`${mine.join('\n')}\n`);
}

const invokedAsScript = process.argv[1]
  && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url);
if (invokedAsScript) {
  try {
    main(process.argv.slice(2));
  } catch (error) {
    process.stderr.write(`vitest_shard_assignment: ${error.message}\n`);
    process.exit(1);
  }
}
