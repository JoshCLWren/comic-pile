import type { components } from '../generated/openapi'
import api from './api'
import { typedOperation } from './typedOperation'
import { isNumber } from '../utils/runtimeChecks'

/**
 * Request budget for one ComicVine series import.
 *
 * The provider fetch plus per-issue adoption is a server-side batch job, so it
 * needs far more headroom than the shared 10s default used for ordinary reads
 * and writes. Anything still slower than this is treated as an unknown outcome
 * and resolved with a status re-check rather than a plain failure.
 */
export const SERIES_IMPORT_TIMEOUT_MS = 120_000

// Roster-backed provider reads (resolve + series issues) page through ComicVine;
// keep above the server-side 50s roster deadline so the browser does not cancel early.
export const COMICVINE_ROSTER_TIMEOUT_MS = 60_000

// Related-issue discovery reads one exact issue's story-arc, character, team and
// creator relationships together. That projection is materially more expensive
// than the ordinary intelligence read, so the shared 10s browser budget expired
// while the server was still working (#6102, #6194). Give the opt-in read the
// same headroom as the roster deadline and let the explicit Retry action own
// genuine failures instead of a silent spinner.
export const COMICVINE_RELATED_TIMEOUT_MS = 60_000

type Schemas = components['schemas']

/** Provider creator on an issue intelligence read. */
export type ComicVineCreator = Schemas['Creator']

/**
 * Local match for a related provider issue. The wire status is an open string;
 * the UI renders only the two states the backend currently emits.
 */
export type ComicVineComicPileMatch = Omit<Schemas['ComicPileMatch'], 'status'> & {
  status: 'read' | 'unread'
}

/** Related provider issue with the narrowed local-match vocabulary above. */
export type ComicVineRelatedIssue = Omit<Schemas['RelatedIssue'], 'comicpile_matches'> & {
  comicpile_matches: ComicVineComicPileMatch[]
}

/** Provider story arc whose members use the narrowed related-issue shape. */
export type ComicVineStoryArc = Omit<Schemas['StoryArc'], 'related_issues'> & {
  related_issues: ComicVineRelatedIssue[]
}

/** Related discovery group keyed by the three entity kinds the UI renders. */
export type ComicVineRelatedDiscoveryGroup = Omit<
  Schemas['RelatedDiscoveryGroup'],
  'kind' | 'related_issues'
> & {
  kind: 'character' | 'team' | 'creator'
  related_issues: ComicVineRelatedIssue[]
}

/** Exact-issue intelligence projection with the UI's narrowed nested models. */
export type ComicVineIssueIntelligence = Omit<
  Schemas['IssueIntelligence'],
  'creators' | 'story_arcs' | 'related_characters' | 'related_teams' | 'related_creators'
> & {
  creators: ComicVineCreator[]
  story_arcs: ComicVineStoryArc[]
  related_characters?: ComicVineRelatedDiscoveryGroup[]
  related_teams?: ComicVineRelatedDiscoveryGroup[]
  related_creators?: ComicVineRelatedDiscoveryGroup[]
}

export type ComicVineImportIssuePayload = Schemas['ImportIssueRequest']
export type ComicVineImportIssueResult = Schemas['ImportIssueResponse']
export type ComicVineImportSeriesPayload = Schemas['ImportSeriesRequest']
export type ComicVineImportSeriesIssueResult = Schemas['ImportSeriesIssueResult']
export type ComicVineImportSeriesResult = Schemas['ImportSeriesResponse']
export type ComicVineSeriesImportStatus = Schemas['SeriesImportStatusResponse']
export type ComicVineSeriesResult = Schemas['ComicVineSeriesResult']
export type ComicVineDiscoveryExplanation = Schemas['DiscoveryExplanation']
export type ComicVineSeriesSearchResponse = Schemas['ComicVineSeriesSearchResponse']
export type ComicVineResolvedIssue = Schemas['ComicVineResolvedIssue']
export type ComicVineResolveResponse = Schemas['ComicVineResolveResponse']
export type ComicVineIssueCandidate = Schemas['ComicVineIssueCandidate']
export type ComicVineSeriesIssuesResponse = Schemas['ComicVineSeriesIssuesResponse']
export type IssueIdentityMapping = Schemas['IssueIdentityMapping']
export type IssueIdentityResponse = Schemas['IssueIdentityResponse']

export function normalizeComicVineVolumeId(
  value: string | number | null | undefined,
): number | null {
  if (value === null || value === undefined) return null
  if (isNumber(value)) {
    return value > 0 ? Math.trunc(value) : null
  }
  const trimmed = value.trim()
  if (!trimmed) return null
  const match = /^4050-(\d+)$/.exec(trimmed)
  const raw = match ? match[1] : trimmed
  if (!/^\d+$/.test(raw)) return null
  const parsed = Number.parseInt(raw, 10)
  return Number.isFinite(parsed) && parsed > 0 ? parsed : null
}

/**
 * Terminal outcome of one bounded ComicVine hydration attempt. Derived from
 * the generated OpenAPI contract so the hand-written service can never drift
 * from the Rust vocabulary (including `persist_failed`) again (#5923).
 */
export type ComicVineHydrationOutcome =
  components['schemas']['MetadataHydrationOutcome']

/**
 * The refresh response is the generated contract, not a tolerated subset: the
 * backend always sends a terminal `outcome`, so callers may rely on it instead
 * of inventing a queued state or an indefinite generic failure (#5923).
 */
export type MetadataRefreshResponse =
  components['schemas']['MetadataRefreshResponse']

export const comicVineApi = {
  getIssueIntelligence: (issueId: number, includeRelated = false) =>
    includeRelated
      ? typedOperation(api, 'get', '/api/v2/issues/{issue_id}/comicvine', {
        path: { issue_id: issueId },
        query: { include_related: true },
        config: { timeout: COMICVINE_RELATED_TIMEOUT_MS },
      })
      : typedOperation(api, 'get', '/api/v2/issues/{issue_id}/comicvine', {
        path: { issue_id: issueId },
      }),
  importIssue: (payload: ComicVineImportIssuePayload) =>
    typedOperation(api, 'post', '/api/v2/comicvine/issues:import', { body: payload }),
  importSeries: (payload: ComicVineImportSeriesPayload) =>
    // A series import adopts every provider issue for one volume, so a long run
    // routinely outlasts the shared 10s client default. The server keeps working
    // after the client gives up, which used to surface as a bogus "Network
    // error" on an import that had already succeeded (#3445). This request gets
    // its own budget instead of raising the default for every other call.
    typedOperation(api, 'post', '/api/v2/comicvine/series:import', {
      body: payload,
      config: { timeout: SERIES_IMPORT_TIMEOUT_MS },
    }),
  getSeriesImportStatus: (volumeId: number) =>
    typedOperation(api, 'get', '/api/v2/comicvine/series/{comicvine_volume_id}/import-status', {
      path: { comicvine_volume_id: volumeId },
    }),
  searchSeries: (query: string, limit = 10, offset = 0, issueId?: number | null) => {
    const params: { q: string; limit: number; offset: number; issue_id?: number } = {
      q: query,
      limit,
      offset,
    }
    if (issueId) params.issue_id = issueId
    return typedOperation(api, 'get', '/api/v2/comicvine/search/series', { query: params })
  },
  resolveIdentity: (input: string) =>
    // Roster-backed: a pasted volume URL resolves the roster before answering.
    typedOperation(api, 'get', '/api/v2/comicvine/resolve', {
      query: { input },
      config: { timeout: COMICVINE_ROSTER_TIMEOUT_MS },
    }),
  getSeriesIssues: (volumeId: number, seriesName = '') =>
    typedOperation(api, 'get', '/api/v2/comicvine/series/{comicvine_volume_id}/issues', {
      path: { comicvine_volume_id: volumeId },
      query: { series_name: seriesName },
      config: { timeout: COMICVINE_ROSTER_TIMEOUT_MS },
    }),
  getIssueIdentity: (issueId: number) =>
    typedOperation(api, 'get', '/api/v2/comicvine/issues/{issue_id}/identity', {
      path: { issue_id: issueId },
    }),
  confirmIdentity: (issueId: number, comicvineIssueId: number) =>
    typedOperation(api, 'post', '/api/v2/comicvine/issues/{issue_id}/identity:confirm', {
      path: { issue_id: issueId },
      body: { comicvine_issue_id: comicvineIssueId },
    }),
  replaceIdentity: (issueId: number, comicvineIssueId: number, reason?: string) =>
    typedOperation(api, 'post', '/api/v2/comicvine/issues/{issue_id}/identity:replace', {
      path: { issue_id: issueId },
      body: { comicvine_issue_id: comicvineIssueId, reason },
    }),
  refreshMetadata: (issueId: number) =>
    typedOperation(api, 'post', '/api/v2/comicvine/issues/{issue_id}/metadata:refresh', {
      path: { issue_id: issueId },
    }),
  applyCorrection: (issueId: number, fieldName: string, canonicalValue: string, reason?: string) =>
    typedOperation(api, 'post', '/api/v2/comicvine/issues/{issue_id}/metadata:correct', {
      path: { issue_id: issueId },
      body: { field_name: fieldName, canonical_value: canonicalValue, reason },
    }),
  listCorrections: (issueId: number) =>
    typedOperation(api, 'get', '/api/v2/comicvine/issues/{issue_id}/metadata:corrections', {
      path: { issue_id: issueId },
    }),
  revertCorrection: (issueId: number, correctionId: number) =>
    typedOperation(api, 'post', '/api/v2/comicvine/issues/{issue_id}/metadata:revert', {
      path: { issue_id: issueId },
      body: { correction_id: correctionId },
    }),
  removeIdentity: (issueId: number) =>
    typedOperation(api, 'delete', '/api/v2/comicvine/issues/{issue_id}/identity', {
      path: { issue_id: issueId },
    }),
}
