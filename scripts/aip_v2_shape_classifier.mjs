export const V2_PREFIX = '/api/v2';
export const FRAGMENTS_DIR = 'docs/api/route-fragments';
export const CATALOGUE_BASELINE_PATH = 'docs/api/route-catalogue-baseline.json';
export const BASELINE_PATH = 'docs/api/v2-aip-shapes-baseline.json';

/** Methods the API may accept at all. */
export const KNOWN_METHODS = new Set(['GET', 'POST', 'PATCH', 'DELETE', 'PUT']);
/** AIP-136 custom methods read with GET or mutate with POST; nothing else. */
const CUSTOM_METHOD_METHODS = new Set(['GET', 'POST']);
/** Bare verbs that belong in `:verbNoun` custom methods, not subpaths. */
const ACTION_VERBS = new Set([
  'activate',
  'apply',
  'approve',
  'archive',
  'cancel',
  'check',
  'compare',
  'confirm',
  'correct',
  'deactivate',
  'delete',
  'detect',
  'dismiss',
  'download',
  'export',
  'import',
  'merge',
  'preview',
  'project',
  'promote',
  'publish',
  'refresh',
  'reject',
  'replace',
  'reset',
  'resolve',
  'restore',
  'retry',
  'revert',
  'search',
  'sync',
  'switch',
  'undo',
  'upload',
  'verify',
]);

const LOWER_CAMEL_CASE = /^[a-z][A-Za-z0-9]*$/;
const REASON_TRAILING_SLASH = 'trailing-slash';
const REASON_EMPTY_PATH = 'empty-resource-path';
const REASON_SEGMENT = 'non-lowercamelcase-segment';
const REASON_ACTION = 'action-shaped-subpath';
const REASON_CUSTOM_NOT_FINAL = 'custom-method-not-final';
const REASON_CUSTOM_MALFORMED = 'custom-method-malformed';
const REASON_CUSTOM_VERB_CASE = 'custom-method-not-lowercamelcase';
const REASON_CUSTOM_METHOD_VERB = 'custom-method-verb';
const REASON_PUT = 'put-mutation';
const REASON_UNKNOWN_METHOD = 'unsupported-verb';

function isParameterSegment(segment) {
  return segment.startsWith('{') && segment.endsWith('}') && segment.length > 2;
}

function staticSegments(apiPath) {
  return apiPath.slice(V2_PREFIX.length).split('/').filter(Boolean);
}

/**
 * Classify one operation against the AIP v2 URL-shape contract.
 *
 * @param {string} method HTTP method as written in the fragment.
 * @param {string} apiPath Absolute request path, e.g. `/api/v2/readingLists/{list_id}`.
 * @returns {string[]} Stable reason codes; empty when the shape conforms.
 */
export function classifyV2Path(method, apiPath) {
  const verb = String(method ?? '').toUpperCase();
  const rawPath = String(apiPath ?? '');
  /** @type {string[]} */
  const reasons = [];

  if (!rawPath.startsWith(V2_PREFIX)) {
    // v1 and unversioned operations are retired through the cutover issues, not
    // through this v2 shape contract.
    return [];
  }
  if (!KNOWN_METHODS.has(verb)) {
    reasons.push(REASON_UNKNOWN_METHOD);
  }
  if (verb === 'PUT') {
    // AIP-134 partial updates are PATCH + update_mask; there is no PUT resource
    // method in the contract this repository targets.
    reasons.push(REASON_PUT);
  }
  if (rawPath === V2_PREFIX || rawPath === `${V2_PREFIX}/`) {
    return [...reasons, REASON_EMPTY_PATH];
  }
  if (rawPath.endsWith('/')) {
    reasons.push(REASON_TRAILING_SLASH);
  }

  const segments = staticSegments(rawPath);
  segments.forEach((segment, index) => {
    if (isParameterSegment(segment)) {
      return;
    }
    const isFinal = index === segments.length - 1;
    if (segment.includes(':')) {
      const parts = segment.split(':');
      if (parts.length !== 2 || parts[0] === '' || parts[1] === '') {
        reasons.push(REASON_CUSTOM_MALFORMED);
        return;
      }
      // AIP-136 attaches a custom method to a lowerCamelCase collection or a
      // parameter segment. The resource half is still subject to AIP-122: an
      // `:verbNoun` suffix must not hide a hyphenated collection from the guard.
      if (!isParameterSegment(parts[0]) && !LOWER_CAMEL_CASE.test(parts[0])) {
        reasons.push(REASON_SEGMENT);
      }
      if (!isFinal) {
        reasons.push(REASON_CUSTOM_NOT_FINAL);
      }
      if (!LOWER_CAMEL_CASE.test(parts[1])) {
        reasons.push(REASON_CUSTOM_VERB_CASE);
      }
      if (!CUSTOM_METHOD_METHODS.has(verb)) {
        reasons.push(REASON_CUSTOM_METHOD_VERB);
      }
      return;
    }
    if (!LOWER_CAMEL_CASE.test(segment)) {
      reasons.push(REASON_SEGMENT);
    }
    if (ACTION_VERBS.has(segment.toLowerCase())) {
      reasons.push(REASON_ACTION);
    }
  });

  return [...new Set(reasons)];
}


