#!/usr/bin/env node
/**
 * CI guard: production native Rust code must not bypass the canonical db
 * checkout/resilience contract by calling pool.get() directly.
 *
 * Allowed: native/roll-service/src/db.rs (canonical implementation) and test
 * modules/files.
 */
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';
import {fileURLToPath} from 'node:url';

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const SRC_DIR = path.join(REPO_ROOT, 'native', 'roll-service', 'src');

function isTestLine(line, inTestModule) {
  return inTestModule;
}

export function findBypasses(source, file) {
  const lines = source.split(/\r?\n/);
  const hits = [];
  let inTestModule = false;
  let braceDepth = 0;
  let sawTestCfg = false;
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (/^\s*#\[cfg\(test\)\]/.test(line)) {
      sawTestCfg = true;
    }
    if (sawTestCfg && /^\s*mod\s+tests\b/.test(line)) {
      inTestModule = true;
    }
    if (inTestModule) {
      for (const ch of line) {
        if (ch === '{') braceDepth += 1;
        if (ch === '}') braceDepth -= 1;
      }
      if (braceDepth <= 0 && line.includes('}')) {
        // keep inTestModule true once entered; test modules usually end file
      }
      continue;
    }
    if (line.includes('pool.get()') && !line.trimStart().startsWith('//')) {
      hits.push({file, line: i + 1, text: line.trim()});
    }
  }
  return hits;
}

export function main() {
  const files = fs.readdirSync(SRC_DIR).filter((f) => f.endsWith('.rs'));
  const bypasses = [];
  for (const file of files.sort()) {
    if (file === 'db.rs') continue;
    const full = path.join(SRC_DIR, file);
    const source = fs.readFileSync(full, 'utf8');
    bypasses.push(...findBypasses(source, path.join('native/roll-service/src', file)));
  }
  // Also check subdirs
  function walk(dir, rel) {
    for (const entry of fs.readdirSync(dir, {withFileTypes: true})) {
      const full = path.join(dir, entry.name);
      const childRel = path.join(rel, entry.name);
      if (entry.isDirectory()) {
        walk(full, childRel);
      } else if (entry.isFile() && entry.name.endsWith('.rs')) {
        if (childRel === path.join('native/roll-service/src', 'db.rs')) continue;
        const source = fs.readFileSync(full, 'utf8');
        bypasses.push(...findBypasses(source, childRel));
      }
    }
  }
  // walk already covered by readdirSync above for top level; walk subdirs
  for (const entry of fs.readdirSync(SRC_DIR, {withFileTypes: true})) {
    if (entry.isDirectory()) {
      walk(path.join(SRC_DIR, entry.name), path.join('native/roll-service/src', entry.name));
    }
  }

  // dedupe
  const seen = new Set();
  const uniq = [];
  for (const h of bypasses) {
    const k = `${h.file}:${h.line}`;
    if (seen.has(k)) continue;
    seen.add(k);
    uniq.push(h);
  }

  if (uniq.length > 0) {
    console.error('db pool bypasses found (use db::checkout / canonical contract):');
    for (const h of uniq) {
      console.error(`  ${h.file}:${h.line}: ${h.text}`);
    }
    process.exit(1);
  }
  console.log('db pool bypass check passed');
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main();
}
