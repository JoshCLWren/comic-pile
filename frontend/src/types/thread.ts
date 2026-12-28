/* Thread, rating and series form types (#7424). */

import type { components, operations } from '../generated/openapi'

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
  /** Exact committed preimage for Undo; null on older responses. */
  undo_snapshot_id?: number | null
  /** Updated issue card returned by the native v2 writer (#7512). */
  issue?: components['schemas']['IssueCard'] | null
  /** Current logical die and last roll after the write (#7512). */
  die_state?: components['schemas']['RollDieStateResponse'] | null
  /** Reader's Roll pool version after the write (#7512). */
  pool_version?: number | null
  /** Server-authored last-read record returned by the write (#7512). */
  last_read?: RollLastReadPayload | null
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

/** Documented query contract of `GET /api/v2/threads`, inferred from its handler (#6756). */
export type ThreadQueryParams = NonNullable<operations['list_threads']['parameters']['query']>

/** One manual creator credit as carried on a thread response. */
export type ManualCreatorCredit = components['schemas']['ManualCreatorCredit']

/** Body of `POST /api/v2/threads`. */
export type ThreadCreatePayload = components['schemas']['ThreadCreateRequest']

/** AIP-134 partial update body for `PATCH /api/v2/threads/{thread_id}`. */
export type ThreadPatchPayload = components['schemas']['ThreadPatchRequest']

/** Response of `POST /api/v2/threads:checkDuplicates`. */
export type CheckPotentialDuplicatesResponse = components['schemas']['CheckDuplicatesResponse']

/** One existing series the Add Series or Edit/Rename forms may be duplicating. */
export type PotentialDuplicateMatch =
  CheckPotentialDuplicatesResponse['matches'][number]

/**
 * How strongly a possible existing volume resembles the candidate series.
 *
 * `same_comicvine_volume` is canonical provider identity; `similar_title` is an
 * uncertain suggestion that never implies identity.
 */
export type PotentialDuplicateMatchType = PotentialDuplicateMatch['match_type']

/** Body of `POST /api/v2/threads:checkDuplicates`. */
export type CheckPotentialDuplicatesRequest = components['schemas']['CheckDuplicatesRequest']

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

/**
 * Body plus path id for `POST /api/v2/threads/{thread_id}:reactivate`.
 *
 * The wire body is the handler's `ReactivateThreadRequest`; `thread_id` is the
 * resource path segment the caller still has to supply.
 */
export type ReactivateThreadPayload =
  components['schemas']['ReactivateThreadRequest'] & { thread_id: number }
