#!/usr/bin/env node
/**
 * CI guard for the API-wide database resilience contract (#6039).
 *
 * The shared deadline installed by `bound_request` is only useful if live code
 * actually uses the canonical abstraction. This checker fails when production
 * Rust code acquires a pool connection directly (bypassing `db::checkout` and
 * its bounded recovery/probe) or resets a fresh `state.request_timeout` per
 * database phase instead of reading the shared `db::db_budget`. Test code is
 * excluded: fixtures may hold sockets directly to inject faults.
 *
 * Node is used to match the existing native route/DB-test guards; the Rust
 * test harness is itself one of the things being guarded.
 */
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import {fileURLToPath} from 'node:url';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SRC_DIR = path.join('native', 'roll-service', 'src');
const CANONICAL_ACQUIRE = path.join(SRC_DIR, 'db.rs').split(path.sep).join('/');

/** Strip the trailing `#[cfg(test)] mod tests { ... }` block from a source file. */
export function productionSource(source) {
  const testModule = /^[ \t]*#\[cfg\(test\)\][ \t]*\r?\n[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+tests[ \t]*\{/m;
  const match = testModule.exec(source);
  return match ? source.slice(0, match.index) : source;
}

/**
 * Find production-code violations in one Rust source file.
 *
 * @param {string} source Full Rust source.
 * @param {string} file Repository-relative path of the file.
 * @returns {string[]} Human-readable findings, each with a line number.
 */
export function findBypasses(source, file) {
  const findings = [];
  const prod = productionSource(source);
  prod.split(/\r?\n/).forEach((line, index) => {
    const where = `${file}:${index + 1}`;
    if (/\.pool\.get\(/.test(line) && file !== CANONICAL_ACQUIRE) {
      findings.push(
        `${where}: direct pool acquisition bypasses db::checkout (bounded recovery + probe)`,
      );
    }
  });
  const timeoutPattern = /tokio::time::timeout\(\s*state\.request_timeout\b/g;
  for (const match of prod.matchAll(timeoutPattern)) {
    const line = prod.slice(0, match.index).split(/\r?\n/).length;
    findings.push(
      `${file}:${line}: per-phase timeout resets the request budget; use db::db_budget(state)`,
    );
  }
  return findings;
}

/**
 * Check the repository (or an injected fixture root) for contract violations.
 *
 * @param {string} root Repository root.
 * @returns {string[]} All findings, including missing contract invariants.
 */
export function checkDbResilienceContract(root = REPO_ROOT) {
  const srcRoot = path.join(root, SRC_DIR);
  const findings = [];
  const sources = new Map();

  function walk(directory) {
    for (const entry of fs.readdirSync(directory, {withFileTypes: true})) {
      const absolute = path.join(directory, entry.name);
      if (entry.isDirectory()) {
        walk(absolute);
      } else if (entry.isFile() && entry.name.endsWith('.rs')) {
        const relative = path.relative(root, absolute).split(path.sep).join('/');
        const source = fs.readFileSync(absolute, 'utf8');
        sources.set(relative, source);
        findings.push(...findBypasses(source, relative));
      }
    }
  }
  walk(srcRoot);

  const lib = sources.get(path.join(SRC_DIR, 'lib.rs').split(path.sep).join('/')) ?? '';
  const db = sources.get(CANONICAL_ACQUIRE) ?? '';
  if (!/REQUEST_DEADLINE\.scope\(/.test(productionSource(lib))) {
    findings.push(`${SRC_DIR}/lib.rs: bound_request must install the shared REQUEST_DEADLINE`);
  }
  for (const phase of ['checkout', 'acquire', 'probe', 'query_one_optional']) {
    const start = db.indexOf(`fn ${phase}(`);
    if (start === -1) {
      findings.push(`${CANONICAL_ACQUIRE}: missing canonical phase ${phase}`);
      continue;
    }
    const end = db.indexOf('\n}', start);
    const body = end === -1 ? db.slice(start) : db.slice(start, end);
    if (!/db_budget\(state\)/.test(body)) {
      findings.push(`${CANONICAL_ACQUIRE}: ${phase} must draw from db_budget(state)`);
    }
  }
  return findings;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const findings = checkDbResilienceContract();
  if (findings.length > 0) {
    console.error('Database resilience contract violations (#6039):');
    for (const finding of findings) {
      console.error(`  - ${finding}`);
    }
    process.exitCode = 1;
  } else {
    console.log('Database resilience contract: all live paths use the shared budget.');
  }
}
