/** @typedef {import("./generate_live_route_census.mjs").Census} Census */
/** @typedef {import("./generate_live_route_census.mjs").Allowlist} Allowlist */
/** @typedef {import("./generate_live_route_census.mjs").Dispositions} Dispositions */
/** @typedef {import("./generate_live_route_census.mjs").Caller[]} Caller */

/**
 * Retired by #6506: the three v1 CBL preview/plan routes under
 * `/api/v1/issue-identity/cbl/` are 404 tombstones now, so they must never
 * reappear as live census rows. The canonical v2 operations are the
 * `cblSources` adoptionPreview singleton and the :planAdoption /
 * :previewReadingGraph custom methods (\#6503, \#6504).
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
