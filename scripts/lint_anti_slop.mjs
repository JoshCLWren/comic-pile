#!/usr/bin/env node
/**
 * Diff-based ratchet for the anti-slop `no-module-mocking` rule.
 *
 * The rule stays `"error"` in `.oxlintrc.json` repo-wide and no exempt-file
 * list is stored anywhere. This wrapper derives the legacy exempt set from
 * the base tree (the merge-base with `main`, or `ANTI_SLOP_BASE_SHA` / `--base`
 * when CI pins one) using the same text forms the rule covers: calls on the
 * `vi` / `jest` test-framework objects (including imports renamed from
 * `vitest` / `@jest/globals`) through their `mock`, `doMock`, and
 * `unstable_mockModule` methods, in dot or computed-string form. It generates
 * a temporary oxlint config (gitignored) that turns the rule off for exactly
 * those base files, then runs oxlint.
 *
 * Finding identity (the ratchet compares identities as multisets, never
 * bare counts): a finding is `(rule id, file path, enclosing anchor,
 * discriminator)`. The anchor is the nearest preceding test/symbol
 * declaration (`describe`/`it`/`test` name, or a named function/class/
 * const), or `<top-level>`. The discriminator is a truncated SHA-256 of
 * the rule id plus the flagged call's source text with all whitespace runs
 * collapsed, so line moves and reformatting keep the identity while any
 * code change inside the flagged construct — a different mocked specifier,
 * different factory body, renamed framework alias — is a different
 * finding. Line numbers are never part of the identity. HEAD (the
 * worktree, so uncommitted local edits count too) fails when any identity's
 * multiplicity exceeds its base multiplicity: a swap (delete one finding,
 * add a different one, even in the same function at a lower total count)
 * therefore fails, and a pure addition of an exact duplicate also fails.
 * Removing findings (burndown) always passes; converting a legacy file
 * needs no list edit.
 *
 * Tolerated: line shifts, blank-line/formatting churn, and moves within
 * the same enclosing anchor. Not tolerated (counts as new): edits inside
 * the flagged construct beyond whitespace, moves across anchors, and
 * renaming the enclosing test/symbol while keeping the violation — a
 * symbol rename plus a violation change in the same PR counts as new,
 * which is acceptable strictness stated plainly. Whole-file renames are
 * handled via `git diff --find-renames` path translation of base
 * identities. Text scanning blanks comments (so comment-only mentions do
 * not count) but not string literals; oxlint stays the AST authority for
 * files outside the derived base set, and for every other rule.
 *
 * Usage:
 *   pnpm run lint:anti-slop            (the entry point CI and devs use)
 *   node scripts/lint_anti_slop.mjs --base <ref> [--check-only|--print-base|--print-identities]
 */
import {execFileSync, spawnSync} from 'node:child_process';
import {existsSync, readFileSync, writeFileSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';

import {
  OBJECT_NAMES,
  NO_MODULE_MOCKING_RULE,
  applyFileRenames,
  compareFindingMultisets,
  countModuleMockCalls,
  escapeRegExp,
  findImportedMockAliases,
  formatIdentity,
  identityKey,
  mockCallPatternSourceForGit,
  moduleMockingIdentities,
} from './lint_anti_slop_findings.mjs';

export {
  NO_MODULE_MOCKING_RULE,
  applyFileRenames,
  compareFindingMultisets,
  countModuleMockCalls,
  findImportedMockAliases,
  formatIdentity,
  identityKey,
  moduleMockingIdentities,
};

export const GENERATED_CONFIG = '.oxlintrc.ratchet.json';
export const BASE_SHA_ENV = 'ANTI_SLOP_BASE_SHA';

const JS_EXTENSIONS = new Set(['.js', '.jsx', '.ts', '.tsx', '.mjs', '.cjs', '.mts', '.cts']);

function globToRegExp(glob) {
  let source = '';
  for (let index = 0; index < glob.length; index += 1) {
    const char = glob[index];
    if (char === '*' && glob[index + 1] === '*') {
      source += '.*';
      index += 1;
      if (glob[index + 1] === '/') index += 1;
    } else if (char === '*') {
      source += '[^/]*';
    } else if (char === '?') {
      source += '[^/]';
    } else {
      source += escapeRegExp(char);
    }
  }
  return new RegExp(`^${source}$`);
}

export function isIgnoredPath(filePath, ignorePatterns) {
  return (ignorePatterns ?? []).some((pattern) => globToRegExp(pattern).test(filePath));
}

export function isScannablePath(filePath, ignorePatterns) {
  return JS_EXTENSIONS.has(path.extname(filePath)) && !isIgnoredPath(filePath, ignorePatterns);
}

/** Minimal JSONC reader: strips comments outside strings and trailing commas. */
export function parseJsonc(text) {
  let result = '';
  let inString = false;
  let escaped = false;
  for (let index = 0; index < text.length; index += 1) {
    const char = text[index];
    const next = text[index + 1];
    if (inString) {
      result += char;
      if (escaped) escaped = false;
      else if (char === '\\') escaped = true;
      else if (char === '"') inString = false;
      continue;
    }
    if (char === '"') {
      inString = true;
      result += char;
    } else if (char === '/' && next === '/') {
      while (index < text.length && text[index] !== '\n') index += 1;
      index -= 1;
    } else if (char === '/' && next === '*') {
      index += 2;
      while (index < text.length && !(text[index] === '*' && text[index + 1] === '/')) index += 1;
      index += 1;
    } else {
      result += char;
    }
  }
  return JSON.parse(result.replace(/,(\s*[}\]])/g, '$1'));
}

/** Build the generated config: committed config plus the derived override. */
export function buildGeneratedConfig(config, baseFiles) {
  const generated = {...config};
  // Preserve any future overrides for other rules; only the stored
  // no-module-mocking exemption (if present) is replaced by the derivation.
  const kept = (config.overrides ?? []).filter(
    (override) => !(override.rules && NO_MODULE_MOCKING_RULE in override.rules),
  );
  const derived =
    baseFiles.length > 0
      ? {files: [...baseFiles], rules: {[NO_MODULE_MOCKING_RULE]: 'off'}}
      : null;
  const overrides = derived ? [...kept, derived] : kept;
  if (overrides.length > 0) generated.overrides = overrides;
  else delete generated.overrides;
  return generated;
}

/** Pick the base ref: explicit flag, then CI env, then merge-base, then HEAD. */
export function chooseBaseRef({explicitRef, envRef, mergeBaseRef, headRef}) {
  for (const candidate of [explicitRef, envRef, mergeBaseRef, headRef]) {
    const ref = String(candidate ?? '').trim();
    if (ref && !/^0+$/.test(ref)) return ref;
  }
  return headRef;
}

function git(root, args) {
  return execFileSync('git', args, {
    cwd: root,
    encoding: 'utf8',
    maxBuffer: 64 * 1024 * 1024,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
}

function gitOrNull(root, args) {
  try {
    return git(root, args);
  } catch {
    return null;
  }
}

function refExists(root, ref) {
  return gitOrNull(root, ['rev-parse', '--verify', '--quiet', `${ref}^{commit}`]) !== null;
}

function resolveBaseRef(root, explicitRef) {
  const mergeBase =
    gitOrNull(root, ['merge-base', 'origin/main', 'HEAD']) ??
    gitOrNull(root, ['merge-base', 'main', 'HEAD']);
  const chosen = chooseBaseRef({
    explicitRef,
    envRef: process.env[BASE_SHA_ENV],
    mergeBaseRef: mergeBase?.trim(),
    headRef: 'HEAD',
  });
  if (!refExists(root, chosen)) {
    throw new Error(
      `anti-slop ratchet base ref "${chosen}" is not available in this checkout; ` +
        'fetch it (CI uses fetch-depth: 0) or pass --base <ref>',
    );
  }
  return git(root, ['rev-parse', `${chosen}^{commit}`]).trim();
}

function stripRefPrefix(line, baseRef) {
  const prefix = `${baseRef}:`;
  return line.startsWith(prefix) ? line.slice(prefix.length) : line;
}

/** Candidate files at base: direct forms plus files with renamed imports. */
function baseCandidateFiles(root, baseRef) {
  const listed =
    gitOrNull(root, ['grep', '-l', '-I', '-E', mockCallPatternSourceForGit(OBJECT_NAMES), baseRef]) ?? '';
  const candidates = new Set(listed.split('\n').filter(Boolean).map((line) => stripRefPrefix(line, baseRef)));
  const aliasImports =
    gitOrNull(root, ['grep', '-l', '-I', '-E', String.raw`\b(vi|jest)\s+as\s+[A-Za-z_$][\w$]*`, baseRef]) ?? '';
  for (const line of aliasImports.split('\n').filter(Boolean)) {
    const file = stripRefPrefix(line, baseRef);
    const aliases = findImportedMockAliases(readBaseFile(root, baseRef, file));
    if (aliases.length === 0) continue;
    const aliasListed =
      gitOrNull(root, ['grep', '-l', '-I', '-E', mockCallPatternSourceForGit(aliases), baseRef]) ?? '';
    for (const aliasLine of aliasListed.split('\n').filter(Boolean)) {
      candidates.add(stripRefPrefix(aliasLine, baseRef));
    }
  }
  return [...candidates];
}

function readBaseFile(root, baseRef, file) {
  return git(root, ['show', `${baseRef}:${file}`]);
}

/** Module-mocking finding identities in the base tree. */
export function baseIdentitiesAt(root, baseRef, ignorePatterns) {
  const identities = [];
  for (const file of baseCandidateFiles(root, baseRef)) {
    if (!isScannablePath(file, ignorePatterns)) continue;
    identities.push(...moduleMockingIdentities(readBaseFile(root, baseRef, file), file));
  }
  return identities;
}

/** Finding identities in the worktree (tracked plus untracked, uncommitted included). */
export function headIdentitiesInWorktree(root, ignorePatterns) {
  const listed = git(root, ['ls-files', '--cached', '--others', '--exclude-standard', '-z']);
  const identities = [];
  for (const file of listed.split('\0').filter(Boolean)) {
    if (!isScannablePath(file, ignorePatterns)) continue;
    let text;
    try {
      text = readFileSync(path.join(root, file), 'utf8');
    } catch {
      continue;
    }
    identities.push(...moduleMockingIdentities(text, file));
  }
  return identities;
}

/** Whole-file rename pairs (old path -> new path) between base and worktree. */
export function findFileRenames(root, baseRef) {
  const renames = new Map();
  const output = gitOrNull(root, ['diff', '--find-renames', '--name-status', '-z', baseRef, '--']);
  if (!output) return renames;
  const tokens = output.split('\0');
  for (let index = 0; index < tokens.length; index += 1) {
    const status = tokens[index];
    if (!status) continue;
    if (status.startsWith('R')) {
      const oldPath = tokens[index + 1];
      const newPath = tokens[index + 2];
      if (oldPath && newPath) renames.set(oldPath, newPath);
      index += 2;
    } else {
      index += 1;
    }
  }
  return renames;
}

function formatComparison({added, removed}) {
  const lines = [];
  for (const entry of added) {
    lines.push(
      `  added ${entry.headCount - entry.baseCount} x (base ${entry.baseCount} -> head ${entry.headCount}): ${formatIdentity(entry.identity)}`,
    );
  }
  for (const entry of removed) {
    lines.push(
      `  removed ${entry.baseCount - entry.headCount} x (base ${entry.baseCount} -> head ${entry.headCount}): ${formatIdentity(entry.identity)}`,
    );
  }
  return lines.join('\n');
}

function resolveOxlintBinary(root) {
  const candidates = [
    path.join(root, 'node_modules', '.bin', 'oxlint'),
    path.join(root, 'frontend', 'node_modules', '.bin', 'oxlint'),
  ];
  return candidates.find((candidate) => existsSync(candidate)) ?? 'oxlint';
}

function parseArgs(argv) {
  const options = {baseRef: null, checkOnly: false, printBase: false, printIdentities: false, oxlintArgs: []};
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === '--') {
      options.oxlintArgs.push(...argv.slice(index + 1));
      break;
    } else if (arg === '--base') {
      index += 1;
      if (!argv[index]) throw new Error('--base requires a ref');
      options.baseRef = argv[index];
    } else if (arg.startsWith('--base=')) {
      options.baseRef = arg.slice('--base='.length);
    } else if (arg === '--check-only') {
      options.checkOnly = true;
    } else if (arg === '--print-base') {
      options.printBase = true;
    } else if (arg === '--print-identities') {
      options.printIdentities = true;
    } else if (arg === '--help' || arg === '-h') {
      options.help = true;
    } else {
      throw new Error(`unknown argument: ${arg}`);
    }
  }
  return options;
}

export function main(argv = process.argv.slice(2)) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  let options;
  try {
    options = parseArgs(argv);
  } catch (error) {
    console.error(`lint_anti_slop: ${error.message}`);
    return 2;
  }
  if (options.help) {
    console.log(
      'Usage: node scripts/lint_anti_slop.mjs [--base <ref>] [--check-only|--print-base|--print-identities] [-- <oxlint args>]',
    );
    return 0;
  }

  const config = parseJsonc(readFileSync(path.join(root, '.oxlintrc.json'), 'utf8'));
  const ignorePatterns = config.ignorePatterns ?? [];
  let baseRef;
  try {
    baseRef = resolveBaseRef(root, options.baseRef);
  } catch (error) {
    console.error(`lint_anti_slop: ${error.message}`);
    return 2;
  }
  const rawBaseIdentities = baseIdentitiesAt(root, baseRef, ignorePatterns);
  const baseFiles = [...new Set(rawBaseIdentities.map((identity) => identity.file))].sort();

  if (options.printBase) {
    for (const file of baseFiles) console.log(file);
    return 0;
  }
  if (options.printIdentities) {
    const sorted = [...rawBaseIdentities].sort((a, b) => identityKey(a).localeCompare(identityKey(b)));
    for (const identity of sorted) console.log(formatIdentity(identity));
    return 0;
  }

  const baseIdentities = applyFileRenames(rawBaseIdentities, findFileRenames(root, baseRef));
  const headIdentities = headIdentitiesInWorktree(root, ignorePatterns);
  const comparison = compareFindingMultisets(baseIdentities, headIdentities);
  const headFiles = new Set(headIdentities.map((identity) => identity.file)).size;
  console.log(
    `anti-slop ratchet: base ${baseRef.slice(0, 12)} has ${baseFiles.length} module-mocking ` +
      `file(s) / ${rawBaseIdentities.length} finding(s); worktree has ${headFiles} / ${headIdentities.length}`,
  );
  if (comparison.added.length > 0) {
    console.error('anti-slop ratchet: new module-mocking findings beyond the base identities; refusing to lint:');
    console.error(formatComparison(comparison));
    console.error(
      'Replace module mocking with a real dependency seam instead of introducing a new finding; ' +
        'there is no exemption list to edit.',
    );
    return 1;
  }
  if (options.checkOnly) return 0;

  const generatedPath = path.join(root, GENERATED_CONFIG);
  writeFileSync(generatedPath, `${JSON.stringify(buildGeneratedConfig(config, baseFiles), null, 2)}\n`, 'utf8');
  const result = spawnSync(resolveOxlintBinary(root), ['-c', GENERATED_CONFIG, ...options.oxlintArgs], {
    cwd: root,
    stdio: 'inherit',
  });
  if (result.error) {
    console.error(`lint_anti_slop: failed to run oxlint (${result.error.message}); run pnpm install first`);
    return 2;
  }
  return result.status ?? 1;
}

const invokedAsScript =
  process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;
if (invokedAsScript) {
  process.exitCode = main();
}
