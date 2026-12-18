/**
 * CBL compare and Reading List candidate responses from the v2 endpoints,
 * mapped onto the UI types the CBL source pages use.
 *
 * The UI contract is declared explicitly instead of being derived from the
 * generated native types: components read these fields directly, so a native
 * rename has to be handled by the mapping below instead of leaking into the UI.
 */
import type { components } from '../generated/openapi'

type CompareCblSourcesV2Response = components['schemas']['CblSourceComparisonResponse']
type GetReadingListCblCandidatesResponse =
  components['schemas']['ReadingListCblCandidatesResponse']

export type CBLCoverageOrderStatus = 'same_order' | 'reordered' | 'not_comparable'

type NativeComparisonMatch = CompareCblSourcesV2Response['candidates'][number]
type NativeReadingListInputEntry = GetReadingListCblCandidatesResponse['entries'][number]

/** One ranked shared source, in the shape the CBL comparison UI renders. */
export interface CBLSourceComparisonMatch {
  list_id: number
  list_name: string
  source_path: string
  source_repository: string
  source_ref: string
  revision_sha: string
  declared_issue_count: number | null
  entries_total: number
  distinct_source_issues: number
  matched_input_count: number
  input_total: number
  matched_occurrence_count: number
  duplicate_match_count: number
  source_only_issue_count: number
  input_coverage_percentage: number
  source_coverage_percentage: number
  order_status: CBLCoverageOrderStatus
  order_pair_count: number
  order_disagreement_count: number
  matched_input_ids: string[]
  missing_input_ids: string[]
  score: number
}

export interface CBLSourceComparisonResponse {
  comicvine_issue_ids: string[]
  input_total: number
  candidates_total: number
  candidates: CBLSourceComparisonMatch[]
}

export type CBLReadingListIdentityStatus = 'confirmed' | 'missing' | 'conflict'

/** One owned Reading List entry, in the shape the CBL finder UI renders. */
export interface CBLReadingListInputEntry {
  position: number
  issue_id: number
  series_name: string
  issue_number: string
  comicvine_issue_id: string | null
  comicvine_issue_ids: string[]
  identity_status: CBLReadingListIdentityStatus
}

export interface CBLReadingListCandidatesResponse {
  list_id: number
  list_name: string
  input_entry_count: number
  input_confirmed_total: number
  input_missing_count: number
  input_conflict_count: number
  input_ids: string[]
  entries: CBLReadingListInputEntry[]
  candidates_total: number
  candidates: CBLSourceComparisonMatch[]
}

function coverageOrderStatus(value: string): CBLCoverageOrderStatus {
  return value === 'same_order' || value === 'reordered' ? value : 'not_comparable'
}

function readingListIdentityStatus(value: string): CBLReadingListIdentityStatus {
  return value === 'confirmed' || value === 'conflict' ? value : 'missing'
}

function mapComparisonMatch(match: NativeComparisonMatch): CBLSourceComparisonMatch {
  return {
    list_id: match.list_id,
    list_name: match.list_name,
    source_path: match.source_path,
    source_repository: match.source_repository,
    source_ref: match.source_ref,
    revision_sha: match.revision_sha,
    declared_issue_count: match.declared_issue_count ?? null,
    entries_total: match.entries_total,
    distinct_source_issues: match.distinct_source_issues,
    matched_input_count: match.matched_input_count,
    input_total: match.input_total,
    matched_occurrence_count: match.matched_occurrence_count,
    duplicate_match_count: match.duplicate_match_count,
    source_only_issue_count: match.source_only_issue_count,
    input_coverage_percentage: match.input_coverage_percentage,
    source_coverage_percentage: match.source_coverage_percentage,
    order_status: coverageOrderStatus(match.order_status),
    order_pair_count: match.order_pair_count,
    order_disagreement_count: match.order_disagreement_count,
    matched_input_ids: match.matched_input_ids,
    missing_input_ids: match.missing_input_ids,
    score: match.score,
  }
}

function mapReadingListEntry(entry: NativeReadingListInputEntry): CBLReadingListInputEntry {
  return {
    position: entry.position,
    issue_id: entry.issue_id,
    series_name: entry.series_name,
    issue_number: entry.issue_number,
    comicvine_issue_id: entry.comicvine_issue_id ?? null,
    comicvine_issue_ids: entry.comicvine_issue_ids,
    identity_status: readingListIdentityStatus(entry.identity_status),
  }
}

export function mapComparisonResponse(
  response: CompareCblSourcesV2Response,
): CBLSourceComparisonResponse {
  return {
    comicvine_issue_ids: response.comicvine_issue_ids,
    input_total: response.input_total,
    candidates_total: response.candidates_total,
    candidates: response.candidates.map(mapComparisonMatch),
  }
}

export function mapCandidatesResponse(
  response: GetReadingListCblCandidatesResponse,
): CBLReadingListCandidatesResponse {
  return {
    list_id: response.list_id,
    list_name: response.list_name,
    input_entry_count: response.input_entry_count,
    input_confirmed_total: response.input_confirmed_total,
    input_missing_count: response.input_missing_count,
    input_conflict_count: response.input_conflict_count,
    input_ids: response.input_ids,
    entries: response.entries.map(mapReadingListEntry),
    candidates_total: response.total,
    candidates: response.candidates.map(mapComparisonMatch),
  }
}
