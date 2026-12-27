import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'
import type { components, operations } from '../generated/openapi'
import { collectAllPages, MAX_ISSUE_COLLECTION_PAGES } from '../pagination/collectAllPages'
import type {
  Issue,
  IssueListResponse,
  ManualCreatorCredit,
  SetCurrentIssueResponse,
  Thread,
} from '../types'

export type { IssueListResponse }

/** Response of GET /v2/issues/{issueId}/affinity (#7023), from the generated contract. */
export type IssueAffinityResponse = components['schemas']['IssueAffinityResponse']

/** One creator credit returned by the bulk thread-creators read. */
export type ThreadIssueCreatorCredit = ManualCreatorCredit & {
  creator_id?: number | null
}

/** Query parameters accepted by the thread creator-credit projection (#5706). */
export interface ThreadIssueCreditsParams {
  page_size?: number
  page_token?: string
}

/** Response of GET /v2/threads/{threadId}/creatorCredits (#5706). */
export interface ThreadIssueCreatorsResponse {
  thread_id: number
  issues: { issue_id: number; creators: ThreadIssueCreatorCredit[] }[]
  /** Total confirmed-mapping issue rows (including rows without stored credits), independent of the page. */
  total_count?: number
  /** Size of this page (1-100, default 100). */
  page_size?: number
  /** Continuation cursor, or null when the projection is exhausted. */
  next_page_token?: string | null
}

export interface IssueReadOperationItem {
  issue_id: number
  thread_id: number
  issue_number: string
  previous_status: string
}

export interface IssueReadOperationResponse {
  id: number
  operation_type: 'bulk_mark_read' | 'bulk_mark_unread'
  created_at: string
  undone_at?: string | null
  items: IssueReadOperationItem[]
}

export interface IssueReadOperationUndoResponse {
  operation: IssueReadOperationResponse
  undone_issue_ids: number[]
  skipped_issue_ids: number[]
}

/** Server cap for issues on one thread (`MAX_ISSUES` in thread_issues.rs). */
const MAX_MIGRATION_ISSUES = 10_000
/** Server cap for one issue-range create (`MAX_ISSUES_PER_REQUEST` in issue_mutation.rs). */
const MAX_ISSUES_PER_CREATE = 1_000
/** Server cap for one bulk read-marker request (`MAX_BULK_ISSUES` in issue_read_state.rs). */
const BULK_READ_MARKER_CHUNK_SIZE = 100

/**
 * Convert an untracked thread into individual v2 issue resources (#5707).
 *
 * The retired one-shot v1 migration action bundled issue creation and
 * reading progress in one server-authoritative call. The v2 contract composes
 * the same result from scoped resources: create the range in bounded chunks
 * (the create endpoint accepts at most 1,000 issues per request), mark the
 * first `lastIssueRead` issues read in bounded bulk requests (the server
 * re-derives queue and reading state), then read the updated thread. No
 * client-side next-unread pointer is stored. Every request is owned-scoped and
 * bounded before any allocation or loop.
 *
 * Reading progress intentionally uses `POST /v2/issue-read-markers` instead of
 * the single-issue `PATCH /v2/issues/{issue_id}` named in the issue. That PATCH
 * (`issue_handler::read_rate_issue`) requires a unique 8-128 character
 * `idempotency_key` per issue and combines status with rating; applying it per
 * issue would create an N+1 write chain for a one-shot conversion. The bulk
 * marker handler (`issue_read_state.rs::bulk_mark`) is owner-scoped, caps one
 * request at 100 issues, re-derives thread counters/read-at/history in one
 * transaction, and leaves rating and Roll state untouched — the equivalent
 * bounded v2 resource for migrating the leading read issues.
 *
 * @param client - HTTP transport used for every request.
 * @param threadId - Thread whose issues are materialized.
 * @param lastIssueRead - Count of leading issues already read.
 * @param totalIssues - Total issue count to create.
 * @returns The updated thread, preserving the migration dialog's wire contract.
 */
export async function migrateThreadToIssues(
  client: HttpClient,
  threadId: number,
  lastIssueRead: number,
  totalIssues: number,
): Promise<Thread> {
  if (
    !Number.isSafeInteger(threadId) || threadId <= 0 ||
    !Number.isSafeInteger(totalIssues) || totalIssues < 1 || totalIssues > MAX_MIGRATION_ISSUES ||
    !Number.isSafeInteger(lastIssueRead) || lastIssueRead < 0 || lastIssueRead > totalIssues
  ) {
    throw new Error('Invalid migration values. Both must be whole numbers and last read must be 0-total.')
  }

  for (let start = 1; start <= totalIssues; start += MAX_ISSUES_PER_CREATE) {
    const end = Math.min(start + MAX_ISSUES_PER_CREATE - 1, totalIssues)
    await client.post<IssueListResponse, { issue_range: string }>(
      `/v2/threads/${threadId}/issues`,
      { issue_range: `${start}-${end}` },
    )
  }
  if (lastIssueRead > 0) {
    const issues = await listOwnedThreadIssues(client, threadId)
    if (issues.length < lastIssueRead) {
      throw new Error('Unable to verify migration reading progress; please retry.')
    }
    await markLeadingIssuesRead(client, issues.slice(0, lastIssueRead))
  }

  return typedOperation(client, 'get', '/api/v2/threads/{thread_id}', { path: { thread_id: threadId } })
}

/** Read the persisted, position-ordered collection before changing progress.
 * Create responses contain only newly created issues, and a retry may contain
 * both newly created and already-read rows. Never mark a partial collection.
 */
async function listOwnedThreadIssues(client: HttpClient, threadId: number): Promise<Issue[]> {
  const { items, stopReason } = await collectAllPages({
    fetchPage: (pageToken): Promise<IssueListResponse> =>
      typedOperation(client, 'get', '/api/v2/threads/{thread_id}/issues', {
        path: { thread_id: threadId },
        query: { page_size: 100, page_token: pageToken ?? undefined },
      }),
    selectItems: (page) => page.issues,
    selectNextToken: (page) => page.next_page_token,
    maxPages: MAX_ISSUE_COLLECTION_PAGES,
  })
  if (stopReason !== 'exhausted' || new Set(items.map((issue) => issue.id)).size !== items.length) {
    throw new Error('Unable to verify the complete issue list; please retry.')
  }
  return items
}

async function markLeadingIssuesRead(client: HttpClient, issues: Issue[]): Promise<void> {
  // The marker endpoint rejects the entire batch if any issue is already read.
  const ids = issues.flatMap((issue) => (issue.status === 'unread' ? [issue.id] : []))
  for (let offset = 0; offset < ids.length; offset += BULK_READ_MARKER_CHUNK_SIZE) {
    await typedOperation(client, 'post', '/api/v2/issue-read-markers', {
      body: { issue_ids: ids.slice(offset, offset + BULK_READ_MARKER_CHUNK_SIZE) },
    })
  }
}

/** Correct the reading frontier without creating a pending Roll offer. */
export async function setThreadCurrentIssue(
  client: HttpClient,
  threadId: number,
  issueNumber: string,
): Promise<SetCurrentIssueResponse> {
  const thread = await typedOperation(client, 'get', '/api/v2/threads/{thread_id}', { path: { thread_id: threadId } })
  if (thread.status !== 'active') throw new Error('Series is not active.')
  const issues = await listOwnedThreadIssues(client, threadId)
  const targetIndex = issues.findIndex((issue) => issue.issue_number === issueNumber.trim())
  if (targetIndex < 0) throw new Error('Issue not found in this series.')
  const target = issues[targetIndex]
  // Make the target unread first so marking the prefix cannot complete the
  // series and change its queue position before reactivating it.
  if (target.status === 'read') {
    await typedOperation(client, 'post', '/api/v2/issue-read-marker-removals', {
      body: { issue_ids: [target.id] },
    })
  }
  await markLeadingIssuesRead(client, issues.slice(0, targetIndex))
  const updated = await typedOperation(client, 'get', '/api/v2/threads/{thread_id}', { path: { thread_id: threadId } })
  return {
    thread_id: updated.id,
    title: updated.title,
    issues_remaining: updated.issues_remaining,
    queue_position: updated.queue_position,
    total_issues: updated.total_issues ?? null,
    reading_progress: updated.reading_progress ?? null,
    issue_id: updated.next_unread_issue_id ?? null,
    issue_number: updated.next_unread_issue_number ?? null,
    next_issue_id: updated.next_unread_issue_id ?? null,
    next_issue_number: updated.next_unread_issue_number ?? null,
  }
}

interface CreateIssuesPayload {
  issue_range: string
  insert_after_issue_id?: number
  append_to_end?: boolean
  strategy?: 'safe_default' | 'numeric_resort'
  expected_issue_ids?: number[]
  accepted_alias_numbers?: string[]
  /** Exact `YYYY-MM-DD` day; the server accepts it only for one new issue (#6656). */
  on_sale_date?: string
}

/** Options shared by the create and preview create calls (#4654). */
export interface IssueCreateOptions {
  insert_after_issue_id?: number | null
  strategy?: 'safe_default' | 'numeric_resort'
  expected_issue_ids?: number[]
  accepted_alias_numbers?: string[]
  /** Exact `YYYY-MM-DD` day for a single created issue; never sent to preview. */
  on_sale_date?: string
}

/** Response of `PATCH /v2/issues/{issue_id}/onSaleDate` (#6656). */
export interface IssueOnSaleDateResponse {
  issue_id: number
  on_sale_date: string | null
}

/** A source-preserving alternative to creating a physical duplicate. */
export interface IssueEditAliasOffer {
  requested_issue_number: string
  existing_issue_id: number
  existing_issue_number: string
  series_title: string
  evidence: string
}

export interface IssuePreviewItem {
  issue_id: number | null
  issue_number: string
  position: number
  is_new: boolean
  /** Human-readable series title so two issues sharing a number stay distinct. */
  series_title?: string
  /** Names of the source reading lists this issue belongs to. */
  source_lists?: string[]
  is_read?: boolean
  is_mapped?: boolean
  has_rating?: boolean
  /** Affected Queue/Roll frontier label, e.g. the current unread issue. */
  frontier_label?: string | null
  /** Human-readable description of this row's order effect. */
  effect?: string
  /** Whether a second physical issue with the same number exists. */
  is_duplicate?: boolean
}

export interface IssueEditPreviewOutcome {
  strategy: 'safe_default' | 'numeric_resort'
  can_commit: boolean
  preserves_existing_relative_order: boolean
  before: IssuePreviewItem[]
  after: IssuePreviewItem[]
  added_issue_numbers: string[]
  graph: {
    status: string
    cycles: Array<{ message: string; edges: Array<{ source: { issue_id: number; issue_number: string; series_title: string }; target: { issue_id: number; issue_number: string; series_title: string }; origin: string; list_name?: string | null }> }>
  }
  conflict_message: string | null
}

export interface IssueEditPreviewResponse {
  thread_id: number
  thread_title: string
  requested_strategy: 'safe_default' | 'numeric_resort'
  default_outcome: IssueEditPreviewOutcome
  numeric_resort_outcome: IssueEditPreviewOutcome | null
  alias_offers?: IssueEditAliasOffer[]
  expected_issue_ids?: number[]
}

/** Query parameters accepted by the thread issue list endpoint. */
export type IssueListParams = NonNullable<operations['list_thread_issues_v2']['parameters']['query']>

/**
 * Issue tracking API service
 * Provides methods for managing comic issues within threads
 */
export function createIssuesApi(client: HttpClient) {
  return {
    /**
     * List issues for a thread with optional status filter and pagination
     * @param threadId - The thread ID to list issues for
     * @param params - Optional query parameters
     * @param params.status - Filter by status ('unread' | 'read')
     * @param params.page_size - Number of issues per page (default: 50)
     * @param params.page_token - Pagination token for next page
     * @returns Paginated list of issues
     */
    list: async (
      threadId: number,
      params?: IssueListParams
    ): Promise<IssueListResponse> => {
      return typedOperation(client, 'get', '/api/v2/threads/{thread_id}/issues', {
        path: { thread_id: threadId },
        query: params,
      })
    },

    /**
     * List stored ComicVine creator credits for mapped issues in a thread
     * (#3461, moved to the canonical v2 projection in #5706). One bounded
     * request covers a page of issue rows; unmapped issues are omitted.
     * @param threadId - The thread ID whose issue credits are listed
     * @param params - Optional page size and continuation token
     * @returns Per-issue creator credits with pagination fields
     */
    listCreators: async (
      threadId: number,
      params?: ThreadIssueCreditsParams
    ): Promise<ThreadIssueCreatorsResponse> => {
      return client.get(`/v2/threads/${threadId}/creatorCredits`, { params })
    },

    /**
     * Create issues from a range format (e.g., "1-25" or "1, 3, 5-7")
     * @param threadId - The thread ID to create issues for
     * @param issueRange - Issue range string to parse and create
     * @param options - Optional insert positioning options
     * @returns List of created issues
     */
    create: async (
      threadId: number,
      issueRange: string,
      options?: IssueCreateOptions
    ): Promise<IssueListResponse> => {
      const payload: CreateIssuesPayload = {
        issue_range: issueRange,
      }

      if (options && 'insert_after_issue_id' in options) {
        if (options.insert_after_issue_id === null) {
          // Explicit "At the end" is distinct from an omitted natural anchor.
          payload.append_to_end = true
        } else {
          payload.insert_after_issue_id = options.insert_after_issue_id
        }
      }
      if (options?.strategy) payload.strategy = options.strategy
      if (options?.expected_issue_ids) payload.expected_issue_ids = options.expected_issue_ids
      if (options?.accepted_alias_numbers) {
        payload.accepted_alias_numbers = options.accepted_alias_numbers
      }
      if (options?.on_sale_date) payload.on_sale_date = options.on_sale_date

      return client.post(`/v2/threads/${threadId}/issues`, payload)
    },

    previewCreate: async (
      threadId: number,
      issueRange: string,
      options?: IssueCreateOptions
    ): Promise<IssueEditPreviewResponse> => {
      const payload: CreateIssuesPayload = { issue_range: issueRange }
      if (options && 'insert_after_issue_id' in options) {
        if (options.insert_after_issue_id === null) payload.append_to_end = true
        else payload.insert_after_issue_id = options.insert_after_issue_id
      }
      if (options?.strategy) payload.strategy = options.strategy
      if (options?.expected_issue_ids) payload.expected_issue_ids = options.expected_issue_ids
      if (options?.accepted_alias_numbers) {
        payload.accepted_alias_numbers = options.accepted_alias_numbers
      }
      return client.post(`/v2/threads/${threadId}/issues/preview`, payload)
    },

    /**
     * Preview a reorder before the queued mutation is accepted (#4654).
     * `issueIds` must list every issue in the series exactly once.
     */
    previewReorder: async (
      threadId: number,
      issueIds: number[],
    ): Promise<IssueEditPreviewResponse> =>
      client.post(`/v2/threads/${threadId}/issues/structure-preview`, {
        operation: 'reorder',
        issue_ids: issueIds,
      }),

    /**
     * Get a single issue by ID
     * @param issueId - The issue ID to retrieve
     * @returns The issue details
     */
    get: async (issueId: number): Promise<Issue> => {
      return typedOperation(client, 'get', '/api/v2/issues/{issue_id}', { path: { issue_id: issueId } })
    },

    /**
     * Set, postpone or clear the on-sale date of one exact owned issue (#6656).
     * `null` clears the date; the write changes no other issue field.
     */
    onSaleDate: async (
      issueId: number,
      onSaleDate: string | null,
    ): Promise<IssueOnSaleDateResponse> => {
      return client.patch<IssueOnSaleDateResponse, { on_sale_date: string | null }>(
        `/v2/issues/${issueId}/onSaleDate`,
        { on_sale_date: onSaleDate },
      )
    },

    /**
     * Mark an issue as read
     * Updates thread's next_unread_issue_id and reading progress
     * @param issueId - The issue ID to mark as read
     */
    markRead: async (issueId: number): Promise<void> => {
      await client.post(`/v2/issues/${issueId}/read-markers`)
    },

    /**
     * Mark an issue as unread
     * Reactivates thread if it was completed
     * @param issueId - The issue ID to mark as unread
     */
    markUnread: async (issueId: number): Promise<void> => {
      await client.delete(`/v2/issues/${issueId}/read-markers`)
    },

    bulkMarkRead: async (issueIds: number[]): Promise<IssueReadOperationResponse> => {
      return client.post(`/v2/issue-read-markers`, { issue_ids: issueIds })
    },

    bulkMarkUnread: async (issueIds: number[]): Promise<IssueReadOperationResponse> => {
      return client.post(`/v2/issue-read-marker-removals`, { issue_ids: issueIds })
    },

    getReadOperation: async (operationId: number): Promise<IssueReadOperationResponse> => {
      return client.get(`/v2/issue-read-operations/${operationId}`)
    },

    undoReadOperation: async (operationId: number): Promise<IssueReadOperationUndoResponse> => {
      return client.post(`/v2/issue-read-operations/${operationId}/undo`)
    },

    /**
     * Move an issue to a new position within its thread
     * @param issueId - The issue ID to move
     * @param afterIssueId - Move after this issue ID, or null to move to the top
     */
    move: async (issueId: number, afterIssueId: number | null): Promise<void> => {
      await client.put<void, { after_issue_id: number | null }>(`/v2/issues/${issueId}/position`, {
        after_issue_id: afterIssueId,
      })
    },

    /**
     * Rewrite the full issue order for a thread
     * @param threadId - The thread whose issues should be reordered
     * @param issueIds - Full ordered list of issue IDs
     */
    reorder: async (threadId: number, issueIds: number[]): Promise<void> => {
      await client.put<void, { issue_ids: number[] }>(`/v2/threads/${threadId}/issue-order`, {
        issue_ids: issueIds,
      })
    },


    /**
     * Migrate a thread to use issue tracking
     * Converts thread from simple format to issue-based tracking
     * @param threadId - The thread ID to migrate
     * @param lastIssueRead - The number of the last issue read
     * @param totalIssues - Total number of issues in the series
     * @returns The updated thread object
     */
    migrateThread: async (threadId: number, lastIssueRead: number, totalIssues: number): Promise<Thread> =>
      migrateThreadToIssues(client, threadId, lastIssueRead, totalIssues),

    /**
     * Get reader-context for an issue
     * Returns bounded series history, exact crossover context, and local reading neighborhood
     * @param issueId - The issue ID to get reader-context for
     * @returns Reader-context response with series, crossovers, and local_chain data
     */
    getReaderContext: (issueId: number, config?: { signal?: AbortSignal }) =>
      typedOperation(client, 'get', '/api/v2/issues/{issue_id}/reader-context', {
        path: { issue_id: issueId },
        config,
      }),

    /**
     * Get the personalized affinity estimate for one exact owned issue (#7023).
     * Sparse history resolves as typed insufficient states with a null
     * estimate, not an error.
     */
    getAffinity: async (issueId: number, config?: { signal?: AbortSignal }): Promise<IssueAffinityResponse> => {
      return typedOperation(client, 'get', '/api/v2/issues/{issue_id}/affinity', {
        path: { issue_id: issueId },
        config,
      })
    },
  }
}

export const issuesApi = createIssuesApi(defaultHttpClient())
