import { existsSync, readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import * as classifier from './aip_v2_shape_classifier.mjs';

export function collectAipShapesEntries(document) {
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
  if (Array.isArray(document.operations)) {
    for (const operation of document.operations) {
      const marker =
        operation?.aip_shape_debt
        ?? operation?.aip_debt
        ?? operation?.shape_debt
        ?? operation?.aip_shapes_debt;
      if (marker) {
        result.push({
          method: operation.method,
          path: operation.path,
          owning_issue:
            operation.owning_issue ?? operation.owningIssue ?? null,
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
  if (Array.isArray(document.entries)) {
    for (const entry of document.entries) {
      if (entry && entry.method && entry.path && (entry.reason || entry.owning_issue)) {
        result.push(entry);
      }
    }
  }
  return result;
}

/**
 * Derive the AIP-shape debt baseline in memory from fragments (and the
 * residual catalogue baseline). Standalone baseline file is used only as a
 * back-compat fallback when present.
 *
 * @param {string} fragmentsDirectory
 * @param {string} [catalogueBaselineFile]
 * @returns {Map<string, {method: string, path: string, owning_issue: number, reason: string}>}
 */
export function loadAipShapesBaseline(fragmentsDirectory, catalogueBaselineFile) {
  const baseline = new Map();
  const files = existsSync(fragmentsDirectory)
    ? readdirSync(fragmentsDirectory).filter(name => name.endsWith('.json')).sort()
    : [];
  for (const fileName of files) {
    const document = JSON.parse(
      readFileSync(path.join(fragmentsDirectory, fileName), 'utf8'),
    );
    for (const entry of collectAipShapesEntries(document)) {
      const method = String(entry?.method ?? '').toUpperCase();
      const apiPath = String(entry?.path ?? '');
      const owner = entry?.owning_issue;
      let reason = String(entry?.reason ?? '').trim();
      if (reason === '') {
        // Derive reason from the shape classifier when an entry omits it.
        reason = classifier.classifyV2Path(method, apiPath).join(',');
      }
      if (!method || !apiPath) continue;
      // Fill reason for marker-based entries that were not classified.
      if (reason === '' && apiPath.startsWith(V2_PREFIX)) {
        reason = classifier.classifyV2Path(method, apiPath).join(',');
      }
      if (reason === '') continue;
      const key = `${method} ${apiPath}`;
      if (baseline.has(key)) continue;
      const resolvedOwner =
        Number.isInteger(owner) && owner > 0
          ? owner
          : null;
      if (resolvedOwner === null) {
        // Fall back to operation owning issue if available via fragments.
      }
      // Validate like loadBaseline for real entries.
      if (!Number.isInteger(resolvedOwner) || resolvedOwner <= 0) {
        // Skip entries without owner rather than throwing; legacy may omit.
        // But loadBaseline requires owner. We'll throw to stay strict.
        throw new Error(
          `derived AIP baseline entry ${key} needs an owning_issue`,
        );
      }
      baseline.set(key, {method, path: apiPath, owning_issue: resolvedOwner, reason});
    }
  }
  if (catalogueBaselineFile && existsSync(catalogueBaselineFile)) {
    const document = JSON.parse(readFileSync(catalogueBaselineFile, 'utf8'));
    for (const entry of collectAipShapesEntries(document)) {
      const method = String(entry?.method ?? '').toUpperCase();
      const apiPath = String(entry?.path ?? '');
      const owner = entry?.owning_issue;
      let reason = String(entry?.reason ?? '').trim();
      if (reason === '') reason = classifier.classifyV2Path(method, apiPath).join(',');
      if (!method || !apiPath || reason === '') continue;
      const key = `${method} ${apiPath}`;
      if (baseline.has(key)) continue;
      if (!Number.isInteger(owner) || owner <= 0) {
        throw new Error(`derived AIP baseline entry ${key} needs an owning_issue`);
      }
      baseline.set(key, {method, path: apiPath, owning_issue: owner, reason});
    }
  }
  // Back-compat: standalone file if present.
  const legacyPath = path.join(fragmentsDirectory, '..', 'v2-aip-shapes-baseline.json');
  if (existsSync(legacyPath)) {
    try {
      const legacy = JSON.parse(readFileSync(legacyPath, 'utf8'));
      for (const entry of Array.isArray(legacy?.entries) ? legacy.entries : []) {
        const method = String(entry?.method ?? '').toUpperCase();
        const apiPath = String(entry?.path ?? '');
        const owner = entry?.owning_issue;
        const reason = String(entry?.reason ?? '').trim();
        const key = `${method} ${apiPath}`;
        if (baseline.has(key)) continue;
        if (!method || !apiPath || !reason) continue;
        if (!Number.isInteger(owner) || owner <= 0) continue;
        baseline.set(key, {method, path: apiPath, owning_issue: owner, reason});
      }
    } catch {}
  }
  return baseline;
}

