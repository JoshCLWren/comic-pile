/**
 * Retired v1 CBL routes that must never reappear as live census rows. A
 * surviving registration is valid only as an explicit 404 tombstone owned by
 * the retiring issue whose disposition records the v2 replacement.
 *
 * #6502 (regression pinned by #5937) retired the v1 CBL comparison POST and the
 * v1 reading-list candidate read that #5713 owned.
 */
export const RETIRED_CBL_ROUTE_KEYS = [
  'POST /api/v1/issue-identity/cbl-sources/compare',
  'GET /api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates',
];
export const RETIRED_CBL_ROUTE_V2_REPLACEMENTS = new Map([
  ['POST /api/v1/issue-identity/cbl-sources/compare', 'POST /api/v2/cblSources:compare'],
  ['GET /api/v1/issue-identity/reading-lists/{list_id}/cbl-candidates',
    'GET /api/v2/reading-lists/{list_id}/cblCandidates'],
]);

/**
 * #6506 retired the three v1 CBL preview/plan routes under
 * `/api/v1/issue-identity/cbl/`. The canonical v2 operations are the
 * `cblSources` adoptionPreview singleton and the :planAdoption /
 * :previewReadingGraph custom methods (#6503, #6504).
 */
export const RETIRED_CBL_ADOPTION_OWNER = 6506;
export const RETIRED_CBL_ADOPTION_V2_REPLACEMENTS = new Map([
  ['GET /api/v1/issue-identity/cbl/{list_id}/adoption-preview',
    'GET /api/v2/cblSources/{source_id}/adoptionPreview'],
  ['POST /api/v1/issue-identity/cbl/{list_id}/adoption-plan',
    'POST /api/v2/cblSources/{source_id}:planAdoption'],
  ['POST /api/v1/issue-identity/cbl/{list_id}/reading-graph-preview',
    'POST /api/v2/cblSources/{source_id}:previewReadingGraph'],
]);
export const RETIRED_CBL_ADOPTION_KEYS = [...RETIRED_CBL_ADOPTION_V2_REPLACEMENTS.keys()];

const TOMBSTONE_GROUPS = [
  {owner: 6502, replacements: RETIRED_CBL_ROUTE_V2_REPLACEMENTS},
  {owner: RETIRED_CBL_ADOPTION_OWNER, replacements: RETIRED_CBL_ADOPTION_V2_REPLACEMENTS},
];

/**
 * Validate every retired route still present in the census.
 *
 * @param {{routes: Array<{method: string, path: string, owner_issue?: unknown,
 *   rollout_status?: unknown, disposition?: unknown}>}} census In-memory census.
 * @returns {string[]} Tombstone invariant failures.
 */
export function tombstoneFailures(census) {
  const failures = [];
  for (const {owner, replacements} of TOMBSTONE_GROUPS) {
    for (const [key, replacement] of replacements) {
      const route = census.routes.find(item => `${item.method} ${item.path}` === key);
      if (!route) continue;
      if (route.owner_issue !== owner) {
        failures.push(`${key}: tombstone owner should be #${owner}, got ${route.owner_issue}`);
      }
      if (route.rollout_status !== 'pinned-404') {
        failures.push(`${key}: tombstone rollout_status should be 'pinned-404', got '${route.rollout_status}'`);
      }
      if (route.disposition !== 'retire-without-replacement' && route.disposition !== replacement) {
        failures.push(`${key}: tombstone disposition must record the v2 replacement, got '${route.disposition}'`);
      }
    }
  }
  return failures;
}
