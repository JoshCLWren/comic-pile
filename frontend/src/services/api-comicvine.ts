import type { components } from '../generated/openapi'
import api from './api'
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

export interface ComicVineCreator {
  creator_id?: number | null
  name: string
  roles: string[]
}

export interface ComicVineComicPileMatch {
  issue_id: number
  thread_id: number
  thread_title: string
  issue_number: string
  status: 'read' | 'unread'
}

export interface ComicVineRelatedIssue {
  comicvine_issue_id: string
  series_name: string | null
  issue_number: string | null
  name: string | null
  cover_date: string | null
  comicvine_url: string | null
  comicpile_matches: ComicVineComicPileMatch[]
}

export interface ComicVineStoryArc {
  comicvine_arc_id: number
  name: string
  comicvine_url: string | null
  related_issues: ComicVineRelatedIssue[]
  total_related_count: number | null
}

export interface ComicVineRelatedDiscoveryGroup {
  kind: 'character' | 'team' | 'creator'
  entity_id: number
  name: string
  comicvine_url: string | null
  related_issues: ComicVineRelatedIssue[]
  total_related_count: number | null
}

export interface ComicVineImportIssuePayload {
  title: string
  comicvine_issue_id: number
  issue_number?: string | null
  comicvine_volume_id?: number | null
  reading_order_id?: number | null
  anchor_before_thread_id?: number | null
  anchor_after_thread_id?: number | null
}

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

export interface ComicVineImportIssueResult {
  thread_id: number
  issue_id: number
  external_identity_id: number
  reading_order_id: number | null
  position: number | null
  total_items: number | null
}

export interface ComicVineImportSeriesPayload {
  comicvine_volume_id: number
  reading_order_id?: number | null
  anchor_before_thread_id?: number | null
  anchor_after_thread_id?: number | null
  already_read_count?: number
}

export interface ComicVineImportSeriesIssueResult {
  comicvine_issue_id: number
  issue_number: string | null
  issue_id: number | null
  outcome: string
  hydration: string
  conflict_detail: string | null
}

export interface ComicVineImportSeriesResult {
  thread_id: number
  series_name: string
  comicvine_volume_id: number
  total_issues_in_series: number
  issues_adopted: number
  issues_skipped: number
  issues_conflict: number
  issue_results: ComicVineImportSeriesIssueResult[]
  reading_order_id: number | null
  position: number | null
  total_items: number | null
  /**
   * False when an existing thread already tracked this ComicVine volume, so a
   * retry adopted into the original series rather than duplicating it.
   */
  thread_created: boolean
}

/**
 * Server truth about whether the calling user already owns this ComicVine
 * volume. A client whose import response was lost re-checks before reporting
 * failure so a committed import is recovered instead of retried as a duplicate.
 */
export interface ComicVineSeriesImportStatus {
  comicvine_volume_id: number
  imported: boolean
  thread_id: number | null
  series_name: string | null
  issue_count: number | null
}

export interface ComicVineIssueIntelligence {
  comicvine_issue_id: string
  comicvine_url: string | null
  series_name: string | null
  series_id: number | null
  issue_number: string | null
  name: string | null
  description: string | null
  image_url: string | null
  cover_date: string | null
  store_date: string | null
  creators: ComicVineCreator[]
  story_arcs: ComicVineStoryArc[]
  related_characters?: ComicVineRelatedDiscoveryGroup[]
  related_teams?: ComicVineRelatedDiscoveryGroup[]
  related_creators?: ComicVineRelatedDiscoveryGroup[]
  metadata_status?: string
  refresh_retry_after_seconds?: number | null
}

export interface ComicVineSeriesResult {
  comicvine_volume_id: number
  name: string
  publisher: string | null
  start_year: number | null
  issue_count: number | null
  site_detail_url: string | null
  image_url: string | null
}

export interface ComicVineSeriesSearchResponse {
  query: string
  results: ComicVineSeriesResult[]
  total_available: number | null
  offset: number
  limit: number
  has_more: boolean
  next_offset: number | null
}

export interface ComicVineMatchEvidence {
  evidence_type: string
  description: string
}

export interface ComicVineVolumeCandidate {
  comicvine_volume_id: number
  name: string
  publisher: string | null
  start_year: number | null
  issue_count: number | null
  site_detail_url: string | null
  image_url: string | null
  score: number
  evidence: ComicVineMatchEvidence[]
}

export interface ComicVineMappingSummary {
  saved: number
  unchanged: number
  unresolved: number
  conflict: number
}

export interface ComicVineExplainableSearchResponse {
  query: string
  candidates: ComicVineVolumeCandidate[]
  total_available: number | null
  offset: number
  limit: number
  has_more: boolean
  next_offset: number | null
  used_thread_context: boolean
  reason?: string | null
  next_steps: string[]
  summary: ComicVineMappingSummary
}

export interface ComicVineResolvedIssue {
  comicvine_issue_id: number
  series_name: string | null
  volume_id: number | null
  issue_number: string | null
  name: string | null
  cover_date: string | null
  store_date: string | null
  image_url: string | null
  site_detail_url: string | null
}

export type ComicVineResolveKind = 'issue' | 'volume' | 'search'

export interface ComicVineResolveResponse {
  input: string
  kind: ComicVineResolveKind
  validation_error: string | null
  issue: ComicVineResolvedIssue | null
  volume: ComicVineSeriesResult | null
  issues: ComicVineIssueCandidate[]
}

export interface ComicVineIssueCandidate {
  comicvine_issue_id: number
  issue_number: string | null
  name: string | null
  cover_date: string | null
  store_date: string | null
  image_url: string | null
  site_detail_url: string | null
}

export interface ComicVineSeriesIssuesResponse {
  comicvine_volume_id: number
  series_name: string
  issues: ComicVineIssueCandidate[]
}

export interface IssueIdentityMapping {
  external_identity_id: number
  provider: string
  comicvine_id: string
  status: string
  confidence: number | null
  evidence_source: string | null
  created_at: string | null
}

export interface IssueIdentityResponse {
  issue_id: number
  thread_id: number
  thread_title: string
  has_confirmed_identity: boolean
  comicvine_issue_id: string | null
  confirmed_mappings: IssueIdentityMapping[]
  candidate_mappings: IssueIdentityMapping[]
  has_unresolved: boolean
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

export interface CanonicalCorrection {
  id: number
  field_name: string
  provider_value: string | null
  canonical_value: string
  provenance: string
  created_by: number
  created_at: string
}

export interface MetadataCorrectionsResponse {
  issue_id: number
  corrections: CanonicalCorrection[]
}

export const comicVineApi = {
  getIssueIntelligence: (issueId: number, includeRelated = false) =>
    includeRelated
      ? api.get<ComicVineIssueIntelligence | null>(`/v2/issues/${issueId}/comicvine`, {
        params: { include_related: true },
        timeout: COMICVINE_RELATED_TIMEOUT_MS,
      })
      : api.get<ComicVineIssueIntelligence | null>(`/v2/issues/${issueId}/comicvine`),
  importIssue: (payload: ComicVineImportIssuePayload) =>
    api.post<ComicVineImportIssueResult, ComicVineImportIssuePayload>('/v2/comicvine/issues:import', payload),
  importSeries: (payload: ComicVineImportSeriesPayload) =>
    // A series import adopts every provider issue for one volume, so a long run
    // routinely outlasts the shared 10s client default. The server keeps working
    // after the client gives up, which used to surface as a bogus "Network
    // error" on an import that had already succeeded (#3445). This request gets
    // its own budget instead of raising the default for every other call.
    api.post<ComicVineImportSeriesResult, ComicVineImportSeriesPayload>(
      '/v2/comicvine/series:import',
      payload,
      { timeout: SERIES_IMPORT_TIMEOUT_MS },
    ),
  getSeriesImportStatus: (volumeId: number) =>
    api.get<ComicVineSeriesImportStatus>(
      `/v2/comicvine/series/${volumeId}/import-status`,
    ),
  searchSeries: (query: string, limit = 10, offset = 0) =>
    api.get<ComicVineSeriesSearchResponse>(`/v2/comicvine/search/series`, { params: { q: query, limit, offset } }),
  explainableSearchSeries: (query: string, limit = 10, offset = 0, threadId?: number, originIssueId?: number) =>
    api.get<ComicVineExplainableSearchResponse>(`/v2/comicvine/search/series/explainable`, {
      params: { q: query, limit, offset, thread_id: threadId, origin_issue_id: originIssueId },
    }),
  resolveIdentity: (input: string) =>
    // Roster-backed: a pasted volume URL resolves the roster before answering.
    api.get<ComicVineResolveResponse>(`/v2/comicvine/resolve`, { params: { input }, timeout: COMICVINE_ROSTER_TIMEOUT_MS }),
  getSeriesIssues: (volumeId: number, seriesName = '') =>
    api.get<ComicVineSeriesIssuesResponse>(`/v2/comicvine/series/${volumeId}/issues`, { params: { series_name: seriesName }, timeout: COMICVINE_ROSTER_TIMEOUT_MS }),
  getIssueIdentity: (issueId: number) =>
    api.get<IssueIdentityResponse>(`/v2/comicvine/issues/${issueId}/identity`),
  confirmIdentity: (issueId: number, comicvineIssueId: number) =>
    api.post<IssueIdentityResponse>(`/v2/comicvine/issues/${issueId}/identity:confirm`, { comicvine_issue_id: comicvineIssueId }),
  replaceIdentity: (issueId: number, comicvineIssueId: number, reason?: string) =>
    api.post<IssueIdentityResponse>(`/v2/comicvine/issues/${issueId}/identity:replace`, { comicvine_issue_id: comicvineIssueId, reason }),
  refreshMetadata: (issueId: number) =>
    api.post<MetadataRefreshResponse>(`/v2/comicvine/issues/${issueId}/metadata:refresh`),
  applyCorrection: (issueId: number, fieldName: string, canonicalValue: string, reason?: string) =>
    api.post<MetadataCorrectionsResponse>(`/v2/comicvine/issues/${issueId}/metadata:correct`, { field_name: fieldName, canonical_value: canonicalValue, reason }),
  listCorrections: (issueId: number) =>
    api.get<MetadataCorrectionsResponse>(`/v2/comicvine/issues/${issueId}/metadata:corrections`),
  revertCorrection: (issueId: number, correctionId: number) =>
    api.post<MetadataCorrectionsResponse>(`/v2/comicvine/issues/${issueId}/metadata:revert`, { correction_id: correctionId }),
  removeIdentity: (issueId: number) =>
    api.delete<IssueIdentityResponse>(`/v2/comicvine/issues/${issueId}/identity`),
}