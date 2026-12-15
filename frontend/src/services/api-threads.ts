import { defaultHttpClient, type HttpClient } from './httpClient'
import { typedOperation } from './typedOperation'
import { setThreadCurrentIssue } from './api-issues'
import type {
  BulkQueueExclusionRequest,
  CheckPotentialDuplicatesRequest,
  CheckPotentialDuplicatesResponse,
  ReactivateThreadPayload,
  SetCurrentIssueResponse,
  Thread,
  ThreadCreatePayload,
  ThreadDetail,
  ThreadListResponse,
  ThreadPatchPayload,
  ThreadQueryParams,
} from '../types'

/** Request for `POST /api/v2/queue-exclusions:stopReadingSeries` (#6746). */
export interface StopReadingSeriesRequest {
  /** Exact owned thread whose publishing series stops. */
  thread_id: number
  /** `auto` (default), `volume`, or `thread`. */
  scope?: 'auto' | 'volume' | 'thread'
  /** Explicit ComicVine volume identity; must match the thread's sole confirmed volume exactly when present. */
  comicvine_volume_id?: string
}

/** Response for `POST /api/v2/queue-exclusions:stopReadingSeries`. */
export interface StopReadingSeriesResponse {
  thread_id: number
  scope: string
  provider?: string
  external_volume_id?: string
  collection_exclusion_id: number
  already_stopped: boolean
  affected_thread_ids: number[]
  excluded_thread_ids: number[]
  abandoned_issue_ids: number[]
  affected_list_ids: number[]
  newly_skipped_entry_count: number
  bypassed_prerequisite_ids: number[]
}

/** Request for `POST /api/v2/queue-exclusions:resumeReadingSeries`. */
export interface ResumeReadingSeriesRequest {
  /** Exact owned thread whose series reading resumes. */
  thread_id: number
}

/** Response for `POST /api/v2/queue-exclusions:resumeReadingSeries`. */
export interface ResumeReadingSeriesResponse {
  thread_id: number
  removed_scopes: string[]
  provider?: string
  external_volume_id?: string
  volume_exclusion_retained: boolean
  restored_thread_ids: number[]
  list_skips_preserved: boolean
}

/** Named query contract for completed/excluded collection list bindings. */
interface CollectionListQueryParams {
  collection: 'completed' | 'excluded'
  search?: string
  sort?: ThreadQueryParams['sort']
  page_size?: number
  page_token?: string
}

/**
 * Build the thread service bound to an HTTP client.
 *
 * @param client - HTTP transport used for every thread request.
 * @returns The thread API bound to `client`.
 */
export function createThreadsApi(client: HttpClient) {
  return {
    list: async (params?: ThreadQueryParams, pageToken?: string | null): Promise<ThreadListResponse> => {
      const queryParams = { ...(params ?? {}) } satisfies ThreadQueryParams;
      if (pageToken) {
        queryParams.page_token = pageToken;
      }
      const response = await client.get<ThreadListResponse>('/v2/threads', {
        params: Object.keys(queryParams).length ? queryParams : undefined,
      })
      return response
    },
    listCompleted: async (search?: string, sort?: ThreadQueryParams['sort'], pageToken?: string | null, pageSize?: number): Promise<ThreadListResponse> => {
      const queryParams: CollectionListQueryParams = { collection: 'completed' };
      if (search) queryParams.search = search;
      if (sort) queryParams.sort = sort;
      if (pageSize) queryParams.page_size = pageSize;
      if (pageToken) queryParams.page_token = pageToken;

      const response = await client.get<ThreadListResponse>('/v2/threads', {
        params: queryParams,
      })
      return response
    },
    listExcluded: async (search?: string, sort?: ThreadQueryParams['sort'], pageToken?: string | null, pageSize?: number): Promise<ThreadListResponse> => {
      const queryParams: CollectionListQueryParams = { collection: 'excluded' };
      if (search) queryParams.search = search;
      if (sort) queryParams.sort = sort;
      if (pageSize) queryParams.page_size = pageSize;
      if (pageToken) queryParams.page_token = pageToken;

      const response = await client.get<ThreadListResponse>('/v2/threads', {
        params: queryParams,
      })
      return response
    },
    get: (id: number) => client.get<ThreadDetail>(`/v2/threads/${id}`),
    /**
     * Resolve owner-scoped thread summaries (id, title and representative
     * cover) for an exact set of thread IDs in one bounded batch read
     * (#6684). Used by the Roll snooze shelf instead of scanning a full
     * Queue page; unowned or missing IDs are simply omitted.
     */
    batchGetSummaries: (threadIds: number[]) =>
      typedOperation(client, 'post', '/api/v2/threads:batchGet', {
        body: { thread_ids: threadIds },
      }),
    create: (data: ThreadCreatePayload) => client.post<Thread, ThreadCreatePayload>('/v2/threads', data),
    /**
     * AIP-134 partial update on the canonical v2 Thread resource. The field mask
     * is derived from the keys the caller actually supplied, so an omitted field
     * can never be cleared by a stale client snapshot (issue #5703).
     */
    update: async (id: number, data: ThreadPatchPayload): Promise<Thread> => {
      const { expected, update_mask: suppliedMask, ...fields } = data
      const mask =
        suppliedMask ??
        Object.entries(fields)
          .filter(([, value]) => value !== undefined)
          .map(([key]) => key)
      const body: ThreadPatchPayload = { ...fields }
      if (mask.length) {
        body.update_mask = mask
      }
      if (expected) {
        body.expected = expected
      }
      return client.patch<Thread, ThreadPatchPayload>(`/v2/threads/${id}`, body)
    },
    /**
     * Removes one series from the active queue through the canonical v2 manual
     * exclusion form (#5933). Omitting `source` is the manual, ungrouped
     * exclusion; the container form belongs to `bulkExclude` (#5931).
     */
    exclude: (id: number) =>
      typedOperation(client, 'post', '/api/v2/queue-exclusions', { body: { thread_ids: [id] } }),
    restore: (id: number) =>
      typedOperation(client, 'post', '/api/v2/queue-exclusions/restore', {
        body: { thread_ids: [id] },
      }),
    bulkExclude: (data: BulkQueueExclusionRequest) =>
      typedOperation(client, 'post', '/api/v2/queue-exclusions', { body: data }),
    bulkRestore: (threadIds: number[]) =>
      typedOperation(client, 'post', '/api/v2/queue-exclusions/restore', {
        body: { thread_ids: threadIds },
      }),
    /**
     * Atomically stop reading one exact publishing series while every other
     * series continues (#6746). One canonical transactional commit.
     */
    stopReadingSeries: (data: StopReadingSeriesRequest) =>
      typedOperation(client, 'post', '/api/v2/queue-exclusions:stopReadingSeries', {
        body: data,
      }),
    /**
     * Restore only the requested thread's series after a stop; personal skips
     * and history are preserved (#6746).
     */
    resumeReadingSeries: (data: ResumeReadingSeriesRequest) =>
      typedOperation(client, 'post', '/api/v2/queue-exclusions:resumeReadingSeries', {
        body: data,
      }),
    checkExcludedStatus: async (threadIds: number[]) => {
      const chunkSize = 1000
      const chunks: number[][] = []
      for (let index = 0; index < threadIds.length; index += chunkSize) {
        chunks.push(threadIds.slice(index, index + chunkSize))
      }
      const results = await Promise.all(
        chunks.map((chunk) =>
          typedOperation(client, 'post', '/api/v2/queue-exclusions/status:check', {
            body: { thread_ids: chunk },
          }),
        ),
      )
      const excluded = new Set<number>()
      const active = new Set<number>()
      for (const result of results) {
        for (const id of result.excluded_thread_ids ?? []) excluded.add(id)
        for (const id of result.active_thread_ids ?? []) active.add(id)
      }
      return {
        excluded_thread_ids: Array.from(excluded),
        active_thread_ids: Array.from(active),
      }
    },
    restoreExclusionGroup: (groupId: number) =>
      typedOperation(client, 'post', '/api/v2/queue-exclusion-groups/{group_id}/restore', {
        path: { group_id: groupId },
      }),
    /**
     * AIP-136 custom method on the Thread resource: the series id is the path
     * segment and the body carries only the bounded new-issue count (#5932).
     */
    reactivate: (data: ReactivateThreadPayload) =>
      typedOperation(client, 'post', '/api/v2/threads/{thread_id}:reactivate', {
        path: { thread_id: data.thread_id },
        body: { issues_to_add: data.issues_to_add },
      }),
    listStale: async (days = 30): Promise<ThreadListResponse> => {
      const response = await client.get<ThreadListResponse>('/v2/threads', {
        params: { collection: 'stale', days },
      })
      return response
    },
    setCurrentIssue: (id: number, issueNumber: string): Promise<SetCurrentIssueResponse> =>
      setThreadCurrentIssue(client, id, issueNumber),
    /**
     * Advisory existing-volume lookup for an Add Series or Edit/Rename
     * candidate (#3612, #5705). Read-only: it never creates, merges, or
     * renames. The canonical v2 surface is a scoped AIP-136 collection custom
     * method, so it never competes with `GET /v2/threads`'s filter/search.
     */
    checkPotentialDuplicates: (data: CheckPotentialDuplicatesRequest) =>
      client.post<CheckPotentialDuplicatesResponse, CheckPotentialDuplicatesRequest>(
        '/v2/threads:checkDuplicates',
        data,
      ),
  }
}

export const threadsApi = createThreadsApi(defaultHttpClient())
