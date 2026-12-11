/** @typedef {import('./generate_live_route_census.mjs').Census} Census */
/** @typedef {import('./generate_live_route_census.mjs').Allowlist} Allowlist */
/** @typedef {import('./generate_live_route_census.mjs').Dispositions} Dispositions */
/** @typedef {import('./generate_live_route_census.mjs').Caller[]} Caller */

/**
 * Retired by #6506: the three v1 CBL preview/plan routes under
 * `/api/v1/issue-identity/cbl/` are 404 tombstones now, so they must never
 * reappear as live census rows. The canonical v2 operations are the
 * `cblSources` adoptionPreview singleton and the :planAdoption /
 * :previewReadingGraph custom methods (#6503, #6504).
 */
export const RETIRED_CBL_ADOPTION_KEYS = [
  'GET /api/v1/issue-identity/cbl/{list_id}/adoption-preview',
  'POST /api/v1/issue-identity/cbl/{list_id}/adoption-plan',
  'POST /api/v1/issue-identity/cbl/{list_id}/reading-graph-preview',
];
export const RETIRED_CBL_ADOPTION_V2_REPLACEMENTS = new Map([
  ['GET /api/v1/issue-identity/cbl/{list_id}/adoption-preview',
    'GET /api/v2/cblSources/{source_id}/adoptionPreview'],
  ['POST /api/v1/issue-identity/cbl/{list_id}/adoption-plan',
    'POST /api/v2/cblSources/{source_id}:planAdoption'],
  ['POST /api/v1/issue-identity/cbl/{list_id}/reading-graph-preview',
    'POST /api/v2/cblSources/{source_id}:previewReadingGraph'],
]);
export const RETIRED_CBL_ADOPTION_OWNER = 6506;

/**
 * Validate invariants that must hold before the artifacts can be committed.
 * @param {Census} census
 * @param {Allowlist} allowlist
 * @param {Dispositions} dispositions
 * @param {Caller[]} callers
 * @param {object} [aipBaseline={}]
 * @returns {string[]} failures
 */
export function validate(census, allowlist, dispositions, callers, aipBaseline = {}) {
  const failures = [];
  const knownDebt = new Set(
    Array.isArray(dispositions.known_unowned_baseline)
      ? dispositions.known_unowned_baseline
      : [],
  );
  const allowKeys = new Set(allowlist.entries.map(entry => `${entry.method} ${entry.path}`));
  const v1Routes = census.routes.filter(route => route.version === 'v1' || route.version === 'unversioned');
  // Stale first-party callers already owned by an open migration are explicit
  // debt, not new v1 drift. #5958 removes the legacy registration they used to
  // match without touching work owned by #5707; the owner removes the callers.
  const staleCallerPaths = new Set(
    (Array.isArray(dispositions.known_stale_callers)
      ? dispositions.known_stale_callers
      : [])
      .filter(entry => entry.path && typeof entry.path === 'string' && Number.isInteger(entry.owner_issue))
      .map(entry => entry.path),
  );

  for (const route of census.routes) {
    const key = `${route.method} ${route.path}`;
    if (route.runtime !== 'native-rust') {
      failures.push(`${key}: runtime '${route.runtime}' is not native-rust`);
    }
    if (route.ingress_destination === 'unknown') {
      failures.push(`${key}: no production ingress destination resolved`);
    }
    if ((route.version === 'v1' || route.version === 'unversioned') && !allowKeys.has(key)) {
      failures.push(`${key}: live legacy route is missing from the retirement allowlist`);
    }
  }
  for (const route of v1Routes) {
    if (route.needs_owner_issue && !knownDebt.has(`${route.method} ${route.path}`)) {
      failures.push(`${route.method} ${route.path}: unowned legacy route (no owner issue and not known baseline debt)`);
    }
    if (!route.disposition || route.disposition === 'needs-owner-disposition') {
      failures.push(`${route.method} ${route.path}: no owner/disposition`);
    }
  }
  for (const key of knownDebt) {
    if (!allowKeys.has(key)) failures.push(`known baseline debt ${key} is not a live allowlisted route`);
  }
  // Stale AIP baseline entries are counted in the summary but never fail the
  // census gate; the CBL retirement pins below are the #5937 regression that
  // #6502 converted from "must stay owned by #5713" to "must stay retired".
  for (const key of RETIRED_CBL_ROUTE_KEYS) {
    // #6502 retired both v1 CBL operations: a surviving registration is valid
    // only as an explicit 404 tombstone owned by #6502.
    const route = census.routes.find(item => `${item.method} ${item.path}` === key);
    if (!route) continue;
    if (route.owner_issue !== 6502) {
      failures.push(`${key}: tombstone owner should be #6502, got ${route.owner_issue}`);
    }
    if (route.rollout_status !== 'pinned-404') {
      failures.push(`${key}: tombstone rollout_status should be 'pinned-404', got '${route.rollout_status}'`);
    }
    if (route.disposition !== 'retire-without-replacement'
      && route.disposition !== RETIRED_CBL_ROUTE_V2_REPLACEMENTS.get(key)) {
      failures.push(`${key}: tombstone disposition must record the v2 replacement, got '${route.disposition}'`);
    }
  }
  for (const key of RETIRED_CBL_ADOPTION_KEYS) {
    // #6506 retired the three v1 CBL preview/plan routes: a surviving
    // registration is valid only as an explicit 404 tombstone owned by #6506.
    const route = census.routes.find(item => `${item.method} ${item.path}` === key);
    if (!route) continue;
    if (route.owner_issue !== RETIRED_CBL_ADOPTION_OWNER) {
      failures.push(`${key}: tombstone owner should be #${RETIRED_CBL_ADOPTION_OWNER}, got ${route.owner_issue}`);
    }
    if (route.rollout_status !== 'pinned-404') {
      failures.push(`${key}: tombstone rollout_status should be 'pinned-404', got '${route.rollout_status}'`);
    }
    if (route.disposition !== 'retire-without-replacement'
      && route.disposition !== RETIRED_CBL_ADOPTION_V2_REPLACEMENTS.get(key)) {
      failures.push(`${key}: tombstone disposition must record the v2 replacement, got '${route.disposition}'`);
    }
  }
  for (const caller of callers) {
    if (!caller.drift_checked) continue;
    if (staleCallerPaths.has(caller.path)) continue;
    const isV1OrBare = caller.path.startsWith('/api/v1/')
      || /^\/api\/[^v/]/.test(caller.path) || /^\/api\/v[^12]/.test(caller.path);
    if (!isV1OrBare) continue;
    const matches = v1Routes.some(route => callerMatchesRoute(caller, route));
    if (!matches) {
      failures.push(`${caller.file}:${caller.line}: new first-party v1/bare call '${caller.raw}' has no allowlisted route`);
    }
  }
  return failures;
}
