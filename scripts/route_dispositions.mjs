import { existsSync, readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';

function emptyDispositions() {
  return {
    families: [],
    overrides: {},
    retired_cross_references: [],
    known_unowned_baseline: [],
    known_stale_callers: [],
  };
}

function mergeDispositions(target, source) {
  if (!source || typeof source !== 'object') return;
  if (Array.isArray(source.families)) target.families.push(...source.families);
  if (source.overrides && typeof source.overrides === 'object') {
    Object.assign(target.overrides, source.overrides);
  }
  if (Array.isArray(source.retired_cross_references)) {
    target.retired_cross_references.push(...source.retired_cross_references);
  }
  if (Array.isArray(source.known_unowned_baseline)) {
    target.known_unowned_baseline.push(...source.known_unowned_baseline);
  }
  if (Array.isArray(source.known_stale_callers)) {
    target.known_stale_callers.push(...source.known_stale_callers);
  }
  // Alias: a top-level entries array of retired cross references.
  if (Array.isArray(source.entries)) {
    target.retired_cross_references.push(...source.entries);
  }
}

function collectDispositionsFromDocument(document) {
  const result = emptyDispositions();
  if (!document || typeof document !== 'object') return result;
  const candidates = [
    document.v1_dispositions,
    document.v1_disposition,
    document.dispositions,
    document.route_dispositions,
    document,
  ];
  for (const candidate of candidates) {
    if (candidate && typeof candidate === 'object' && !Array.isArray(candidate)) {
      // Only merge if it looks like a dispositions object.
      if (
        Array.isArray(candidate.families)
        || candidate.overrides
        || Array.isArray(candidate.retired_cross_references)
        || Array.isArray(candidate.known_unowned_baseline)
        || Array.isArray(candidate.known_stale_callers)
      ) {
        mergeDispositions(result, candidate);
        break;
      }
    }
  }
  return result;
}

function collectAipEntriesFromDocument(document) {
  const result = [];
  if (!document || typeof document !== 'object') return result;
  const keys = [
    'aip_shapes_baseline',
    'aip_v2_shapes_baseline',
    'aip_shapes',
    'aip_baseline',
    'aip_v2_shapes',
  ];
  for (const key of keys) {
    const value = document[key];
    if (Array.isArray(value)) result.push(...value);
    else if (value && typeof value === 'object' && Array.isArray(value.entries)) {
      result.push(...value.entries);
    }
  }
  // Operation-level debt markers.
  if (Array.isArray(document.operations)) {
    for (const operation of document.operations) {
      if (!operation || typeof operation !== 'object') continue;
      const marker =
        operation.aip_shape_debt
        ?? operation.aip_debt
        ?? operation.shape_debt
        ?? operation.aip_shapes_debt;
      if (marker) {
        result.push({
          method: operation.method,
          path: operation.path,
          owning_issue: operation.owning_issue ?? operation.owningIssue ?? null,
          reason:
            typeof marker === 'string'
              ? marker
              : Array.isArray(marker)
                ? marker.join(',')
                : null,
        });
      }
    }
  }
  // top-level entries (standalone shape)
  if (Array.isArray(document.entries)) {
    // Heuristic: entries with method+path+reason are AIP debt.
    for (const entry of document.entries) {
      if (entry && entry.method && entry.path && (entry.reason || entry.owning_issue)) {
        result.push(entry);
      }
    }
  }
  return result;
}




function readJsonIfExists(file) {
  if (!existsSync(file)) return null;
  try { return JSON.parse(readFileSync(file, 'utf8')); } catch { return null; }
}

const DEFAULT_ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname), '..');
export function deriveDispositions(root = DEFAULT_ROOT) {
  const result = emptyDispositions();
  const fragmentDir = path.join(root, 'docs/api/route-fragments');
  if (existsSync(fragmentDir)) {
    for (const name of readdirSync(fragmentDir).sort()) {
      if (!name.endsWith('.json')) continue;
      const doc = readJsonIfExists(path.join(fragmentDir, name));
      mergeDispositions(result, collectDispositionsFromDocument(doc));
    }
  }
  const cat = readJsonIfExists(path.join(root, 'docs/api/route-catalogue-baseline.json'));
  mergeDispositions(result, collectDispositionsFromDocument(cat));
  // Back-compat: standalone file if present.
  const legacy = readJsonIfExists(path.join(root, 'docs/api/v1-route-dispositions.json'));
  if (legacy) mergeDispositions(result, legacy);
  // Dedupe known arrays
  result.known_unowned_baseline = [...new Set(result.known_unowned_baseline)];
  return result;
}

export function deriveAipBaseline(root = DEFAULT_ROOT) {
  const entries = [];
  const seen = new Set();
  const fragmentDir = path.join(root, 'docs/api/route-fragments');
  if (existsSync(fragmentDir)) {
    for (const name of readdirSync(fragmentDir).sort()) {
      if (!name.endsWith('.json')) continue;
      const doc = readJsonIfExists(path.join(fragmentDir, name));
      for (const entry of collectAipEntriesFromDocument(doc)) {
        const key = `${String(entry.method).toUpperCase()} ${entry.path}`;
        if (seen.has(key)) continue;
        seen.add(key);
        entries.push(entry);
      }
    }
  }
  const cat = readJsonIfExists(path.join(root, 'docs/api/route-catalogue-baseline.json'));
  if (cat) {
    for (const entry of collectAipEntriesFromDocument(cat)) {
      const key = `${String(entry.method).toUpperCase()} ${entry.path}`;
      if (seen.has(key)) continue;
      seen.add(key);
      entries.push(entry);
    }
  }
  const legacy = readJsonIfExists(path.join(root, 'docs/api/v2-aip-shapes-baseline.json'));
  if (legacy && Array.isArray(legacy.entries)) {
    for (const entry of legacy.entries) {
      const key = `${String(entry.method).toUpperCase()} ${entry.path}`;
      if (seen.has(key)) continue;
      seen.add(key);
      entries.push(entry);
    }
  }
  return {schema_version: 1, entries};
}

