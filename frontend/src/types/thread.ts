/* Thread, rating and series form types (#7424). */

import type { components } from '../generated/openapi'

/**
 * Represents a comic thread/series
 */
// The backend column remains inert until #6087 retires it; hide the generated
// field at the frontend boundary so no consumer can reintroduce it.
export type Thread = Omit<components['schemas']['ThreadResponse'], 'format'>

/** Thread returned by `POST /api/v2/threads/{thread_id}:reactivate` (#6756). */
export type ReactivatedThread = components['schemas']['NativeThreadResponse']

/**
 * `GET /api/v2/threads/{id}` adds the owner's finished-publishing mark (#6795).
 * Optional because list rows and older cached copies never carry it.
 */
export type ThreadDetail = Thread &
  Partial<Pick<components['schemas']['ThreadDetailResponse'], 'publishing_run_complete'>>

/**
 * Thread response with roll reconciliation (formerly from POST /v1/rate/ #2720,
 * now from PATCH /api/v2/issues/{issue_id} via native Rust).
 *
 * The rate contract is additive: it keeps every `ThreadResponse` top-level
 * field so a rate result stays thread-shaped wherever it is cached, and adds
 * the `roll_reconciliation.session last-read` record built from committed
 * post-rate state. Typing the mutation response here keeps the reconciliation
 * data on the wire instead of dropping it at the service boundary.
 */
export type RateResponsePayload = Omit<components['schemas']['ThreadResponse'], 'format'> & {
  /** Actual read time of the issue returned by the native v2 writer. */
  rated_issue_read_at?: string | null
  /** Committed logical die after a Roll-offer rating; null for direct reads. */
  die_after?: number | null
  roll_reconciliation?: {
    last_read: RollLastReadPayload
  }
}

/** The session last-read record shared by the v2 bootstrap and rate responses. */
export type RollLastReadPayload = {
  issue_id?: number | null
  issue_number?: string | null
  thread_id?: number | null
  thread_title?: string | null
  read_at?: string | null
  cover_url?: string | null
}

/** Optional canonical-series reader context the last-read strip may join with. */
export interface LastReadSeriesStats {
  /** Canonical-series average rating, or null while identity/stats are unavailable. */
  averageRating: number | null
  /** Number of the reader's ratings contributing to the average. */
  ratingCount: number | null
  /** Issues the reader has read in the canonical series, or thread-scope count. */
  readCount: number | null
  /** Full stored provider/catalog run length; never an owned-issue proxy. */
  issueCount: number | null
  /** Which scope `readCount`/`issueCount` describe. */
  scope: 'canonical_series_run' | 'thread'
}

/**
 * Read the manual creator credits off a thread-shaped object without a cast.
 *
 * The generated client schema is regenerated from the OpenAPI document, and
 * the checked-in copy can lag behind the server's live response. Rather than
 * asserting the field away at each call site, normalize it through this helper
 * so the read is centralized. The server always returns the column (it
 * defaults to an empty list), so an absent value is treated as an empty list.
 *
 * Args:
 *     thread: Any thread-shaped object carrying a manual_creator_credits field.
 *
 * Returns:
 *     The stored manual creator credits, or an empty list when absent.
 */
export function getManualCreatorCreditList(
  thread: { manual_creator_credits?: ManualCreatorCredit[] | null },
): ManualCreatorCredit[] {
  return thread.manual_creator_credits ?? []
}

export interface ThreadQueryParams {
  search?: string;
  sort?: 'position' | 'title' | 'created';
  /** Alias of `sort` (legacy parameter name). */
  order_by?: 'position' | 'title' | 'created';
  /** Filtered collection read. Defaults to active queue when omitted. */
  collection?: 'active' | 'completed' | 'excluded' | 'stale';
  /** Stale horizon in days (collection=stale only). */
  days?: number;
  browse?: 'all' | 'unmapped' | 'missing_cover' | 'upcoming';
  page_size?: number;
  page_token?: string;
}

export interface ManualCreatorCredit {
  name: string;
  roles: string[];
}

export interface ThreadCreatePayload {
  title: string;
  issues_remaining: number;
  total_issues?: number;
  notes?: string | null;
  manual_creator_credits?: ManualCreatorCredit[];
}

export interface ThreadUpdatePayload {
  title?: string;
  notes?: string | null;
  manual_creator_credits?: ManualCreatorCredit[];
}

/** AIP-134 partial update body for `PATCH /api/v2/threads/{thread_id}`. */
export interface ThreadPatchPayload {
  title?: string;
  issues_remaining?: number | null;
  notes?: string | null;
  manual_creator_credits?: ManualCreatorCredit[] | null;
  is_test?: boolean;
  /** The owner's assertion that the series' publishing run has ended (#6795). */
  publishing_run_complete?: boolean;
  /** Explicit field mask. Derived from supplied keys when omitted. */
  update_mask?: string[];
  /** Stale-client precondition; 409 with current values on mismatch. */
  expected?: {
    title?: string;
    notes?: string | null;
    manual_creator_credits?: ManualCreatorCredit[];
  };
}

/**
 * How strongly a possible existing volume resembles the candidate series.
 *
 * `same_comicvine_volume` is canonical provider identity; `similar_title` is an
 * uncertain suggestion that never implies identity.
 */
export type PotentialDuplicateMatchType = 'same_comicvine_volume' | 'similar_title';

/** One existing series the Add Series or Edit/Rename forms may be duplicating. */
export interface PotentialDuplicateMatch {
  thread_id: number;
  title: string;
  status: string;
  issues_remaining: number;
  total_issues: number | null;
  /** ComicVine volume the existing series is confirmed as, when known. */
  comicvine_volume_id: number | null;
  /** Confirmed ComicVine publication start year, when known. */
  start_year: number | null;
  match_type: PotentialDuplicateMatchType;
}

export interface CheckPotentialDuplicatesRequest {
  title: string;
  comicvine_volume_id?: number;
  exclude_thread_id?: number;
}

export interface CheckPotentialDuplicatesResponse {
  matches: PotentialDuplicateMatch[];
}

export interface MoveToPositionPayload {
  id: number;
  position: number;
}

/**
 * One rating request for the native issue writer.
 *
 * Only the fields the native `PATCH /api/v2/issues/{issue_id}` contract needs,
 * plus the thread id the reconciliation paths already use. The client retry key
 * is generated by the rating service, so a retry of an unanswered intent
 * replays instead of rating twice.
 */
export interface RatePayload {
  thread_id: number;
  rating: number;
  /** The exact owned issue being rated. */
  issue_id: number;
  /**
   * "roll_offer" finishes the issue Roll offered, so the server applies the
   * Roll completion effects. "direct" is a manual Thread-row rating.
   */
  source: 'direct' | 'roll_offer';
}

export interface ReactivateThreadPayload {
  thread_id: number;
  issues_to_add: number;
}
