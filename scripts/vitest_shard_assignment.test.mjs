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

[...content truncated - continuing to write the full file]
