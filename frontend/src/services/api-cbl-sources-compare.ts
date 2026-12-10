/**
 * CBL compare and Reading List candidate responses from the v2 endpoints,
 * mapped onto the UI types the CBL source pages use.
 */
import type {
  CompareCblSourcesV2Response,
  GetReadingListCblCandidatesResponse,
} from '../generated/nativeV2Client'

export type CBLCoverageOrderStatus = 'same_order' | 'reordered' | 'not_comparable'

type NativeComparisonMatch = CompareCblSourcesV2Response['candidates'][number]

export interface CBLSourceComparisonMatch
  extends Omit<NativeComparisonMatch, 'declared_issue_count' | 'order_status'> {
  declared_issue_count: number | null
  order_status: CBLCoverageOrderStatus
}

export interface CBLSourceComparisonResponse
  extends Omit<CompareCblSourcesV2Response, 'candidates'> {
  candidates: CBLSourceComparisonMatch[]
}

export type CBLReadingListIdentityStatus = 'confirmed' | 'missing' | 'conflict'

type NativeReadingListInputEntry = GetReadingListCblCandidatesResponse['entries'][number]

export interface CBLReadingListInputEntry
  extends Omit<NativeReadingListInputEntry, 'comicvine_issue_id' | 'identity_status'> {
  comicvine_issue_id: string | null
  identity_status: CBLReadingListIdentityStatus
}

export interface CBLReadingListCandidatesResponse
  extends Omit<GetReadingListCblCandidatesResponse, 'entries' | 'candidates' | 'total' | 'page' | 'page_size' | 'total_pages' | 'has_next' | 'has_previous' | 'next_page_token' | 'previous_page_token'> {
  candidates_total: GetReadingListCblCandidatesResponse['total']
  entries: CBLReadingListInputEntry[]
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
    ...match,
    declared_issue_count: match.declared_issue_count ?? null,
    order_status: coverageOrderStatus(match.order_status),
  }
}

export function mapComparisonResponse(response: CompareCblSourcesV2Response): CBLSourceComparisonResponse {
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
    candidates_total: response.total,
    candidates: response.candidates.map(mapComparisonMatch),
    entries: response.entries.map((entry) => ({
      ...entry,
      comicvine_issue_id: entry.comicvine_issue_id ?? null,
      identity_status: readingListIdentityStatus(entry.identity_status),
    })),
  }
}
