import { act, renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import type { InfiniteData } from '@tanstack/react-query'
import { afterEach, beforeEach, expect, it, vi, describe } from 'vitest'
import { cast } from '../utils/cast'
import {
  flattenIssuePages,
  getIssueTotalCount,
  useReorderIssues,
  useThreadDependencies,
  useThreadIssuePages,
  useToggleIssueStatus,
} from '../hooks/useThreadIssues'
import type { IssueListResponse } from '../services/api-issues'
import type { Issue, Thread } from '../types'
import { queryClient } from '../query/queryClient'
import { queryKeys } from '../query/queryKeys'
import { applyIssueReadSnapshotToCache } from '../query/cacheEffects'
import type { HandlerMap, LedgerResponse } from '../test/network-budget/requestLedger'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'

function makeIssue(overrides: Partial<Issue> & { id: number; issue_number: string }): Issue {
  return {
    thread_id: 1,
    status: 'unread',
    read_at: null,
    created_at: new Date().toISOString(),
    ...overrides,
  }
}

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } })
  return function Wrapper({ children }: { children: ReactNode }) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

type QueuedResponse = LedgerResponse | Promise<LedgerResponse>

function shift(queue: QueuedResponse[], fallback: QueuedResponse): QueuedResponse {
  return queue.length > 0 ? queue.shift()! : fallback
}

let transport: ReadingListTransport
let listResponses: QueuedResponse[]
let depsResponses: QueuedResponse[]
let markReadResponses: QueuedResponse[]
let markUnreadResponses: QueuedResponse[]
let reorderResponses: QueuedResponse[]

beforeEach(() => {
  queryClient.clear()
  listResponses = []
  depsResponses = []
  markReadResponses = []
  markUnreadResponses = []
  reorderResponses = []
  const handlers: HandlerMap = {}
  for (const id of [1, 2]) {
    handlers[`GET /api/v2/threads/${id}/issues`] = () =>
      shift(listResponses, { data: { issues: [], total_count: 0, page_size: 50, next_page_token: null } })
  }
  for (const id of [1, 9]) {
    handlers[`GET /api/v2/threads/${id}/issueDependencies`] = () => shift(depsResponses, { data: { issues: [] } })
  }
  for (const id of [50, 90]) {
    handlers[`POST /api/v2/issues/${id}/read-markers`] = () => shift(markReadResponses, { data: {} })
    handlers[`DELETE /api/v2/issues/${id}/read-markers`] = () => shift(markUnreadResponses, { data: {} })
  }
  for (const id of [14, 15, 92]) {
    handlers[`PUT /api/v2/threads/${id}/issue-order`] = () => shift(reorderResponses, { data: {} })
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('flattenIssuePages and getIssueTotalCount', () => {
  it('returns empty for undefined and flattens pages', () => {
    expect(flattenIssuePages(undefined)).toEqual([])
    expect(getIssueTotalCount(undefined)).toBe(0)

    const issueA = makeIssue({ id: 1, issue_number: '1' })
    const issueB = makeIssue({ id: 2, issue_number: '2' })
    const data = cast<InfiniteData<IssueListResponse>>({
      pages: [
        { issues: [issueA], total_count: 2, page_size: 50, next_page_token: 'tok' },
        { issues: [issueB], total_count: 2, page_size: 50, next_page_token: null },
      ],
      pageParams: [null, 'tok'],
    })

    expect(flattenIssuePages(data)).toEqual([issueA, issueB])
    expect(getIssueTotalCount(data)).toBe(2)
  })

  it('handles empty pages and missing total_count', () => {
    const empty = cast<InfiniteData<IssueListResponse>>({ pages: [], pageParams: [] })
    expect(flattenIssuePages(empty)).toEqual([])
    expect(getIssueTotalCount(empty)).toBe(0)
    expect(flattenIssuePages(cast<InfiniteData<IssueListResponse>>({}))).toEqual([])
  })
})

describe('useThreadIssuePages', () => {
  it('loads paginated issues and supports status filter', async () => {
    const issue = makeIssue({ id: 10, issue_number: '10' })
    listResponses.push({
      data: {
        issues: [issue],
        total_count: 1,
        page_size: 50,
        next_page_token: null,
      },
    })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useThreadIssuePages(1, { status: 'unread' }), { wrapper })

    await waitFor(() => expect(result.current.data?.pages[0].issues).toEqual([issue]))
    expect(transport.calls('GET /api/v2/threads/1/issues')).toHaveLength(1)
    expect(transport.calls('GET /api/v2/threads/1/issues')[0]?.query).toEqual({
      status: ['unread'],
      page_size: ['100'],
    })
    expect(result.current.hasNextPage).toBe(false)
  })

  it('paginates via next_page_token', async () => {
    const first = makeIssue({ id: 20, issue_number: '20' })
    const second = makeIssue({ id: 21, issue_number: '21' })
    listResponses.push(
      {
        data: {
          issues: [first],
          total_count: 2,
          page_size: 50,
          next_page_token: 'tok1',
        },
      },
      {
        data: {
          issues: [second],
          total_count: 2,
          page_size: 50,
          next_page_token: null,
        },
      },
    )

    const wrapper = createWrapper()
    const { result } = renderHook(() => useThreadIssuePages(2), { wrapper })

    await waitFor(() => expect(result.current.data?.pages[0].issues).toEqual([first]))
    expect(result.current.hasNextPage).toBe(true)

    await act(async () => {
      await result.current.fetchNextPage()
    })

    await waitFor(() => expect(result.current.data?.pages).toHaveLength(2))
    expect(flattenIssuePages(result.current.data)).toEqual([first, second])
  })
})

describe('useThreadDependencies', () => {
  it('maps dependencies with incoming or outgoing', async () => {
    depsResponses.push({
      data: {
        issues: [
          { issue_id: 1, incoming: [{ dependency_id: 1, source_issue_id: 2, source_issue_number: '2', source_thread_id: 1, source_thread_title: 'T' }], outgoing: [] },
          { issue_id: 2, incoming: [], outgoing: [{ dependency_id: 2, source_issue_id: 2, source_issue_number: '2', source_thread_id: 1, source_thread_title: 'T' }] },
          { issue_id: 3, incoming: [], outgoing: [] },
        ],
      },
    })

    const wrapper = createWrapper()
    const { result } = renderHook(() => useThreadDependencies(1), { wrapper })

    await waitFor(() => expect(Object.keys(result.current.data ?? {})).toEqual(['1', '2']))
    expect(result.current.data?.[1].incoming).toHaveLength(1)
    expect(result.current.data?.[2].outgoing).toHaveLength(1)
  })

  it('returns empty map when no deps', async () => {
    depsResponses.push({ data: { issues: [] } })
    const wrapper = createWrapper()
    const { result } = renderHook(() => useThreadDependencies(9), { wrapper })
    await waitFor(() => expect(result.current.data).toEqual({}))
  })
})

describe('mutations', () => {
  it('toggles issue status with optimistic update and rollback on failure', async () => {
    const issue = makeIssue({ id: 50, issue_number: '50', status: 'unread' })

    // seed singleton cache
    queryClient.setQueryData<Issue[]>(queryKeys.thread.issuePagesAll(10), [issue])

    const wrapper = createWrapper()
    const { result } = renderHook(() => useToggleIssueStatus(10), { wrapper })

    await act(async () => {
      await result.current.mutateAsync({ issue, nextStatus: 'read' })
    })
    expect(transport.calls('POST /api/v2/issues/50/read-markers')).toHaveLength(1)

    await act(async () => {
      await result.current.mutateAsync({ issue: { ...issue, status: 'read' }, nextStatus: 'unread' })
    })
    expect(transport.calls('DELETE /api/v2/issues/50/read-markers')).toHaveLength(1)

    // failure rollback
    markReadResponses.push({ status: 500, data: { detail: 'fail' } })
    const before = queryClient.getQueryData<Issue[]>(queryKeys.thread.issuePagesAll(10))
    await expect(act(async () => result.current.mutateAsync({ issue, nextStatus: 'read' }))).rejects.toThrow()
    expect(queryClient.getQueryData<Issue[]>(queryKeys.thread.issuePagesAll(10))).toEqual(before)
  })

  it('reorders issues with optimistic map and rollback', async () => {
    const a = makeIssue({ id: 70, issue_number: '70' })
    const b = makeIssue({ id: 71, issue_number: '71' })
    const c = makeIssue({ id: 72, issue_number: '72' })
    queryClient.setQueryData<Issue[]>(queryKeys.thread.issuePagesAll(14), [a, b, c])

    const wrapper = createWrapper()
    const { result } = renderHook(() => useReorderIssues(14), { wrapper })

    await act(async () => {
      await result.current.mutateAsync([72, 70, 71])
    })
    expect(jsonBody(transport.calls('PUT /api/v2/threads/14/issue-order')[0]!)).toEqual({ issue_ids: [72, 70, 71] })

    // rollback on failure
    queryClient.setQueryData<Issue[]>(queryKeys.thread.issuePagesAll(14), [a, b, c])
    reorderResponses.push({ status: 500, data: { detail: 'reorder fail' } })
    await expect(act(async () => result.current.mutateAsync([71, 72]))).rejects.toThrow()
  })

  it('handles reorder with missing ids', async () => {
    const a = makeIssue({ id: 80, issue_number: '80' })
    queryClient.setQueryData<Issue[]>(queryKeys.thread.issuePagesAll(15), [a])
    const wrapper = createWrapper()
    const { result } = renderHook(() => useReorderIssues(15), { wrapper })
    await act(async () => {
      await result.current.mutateAsync([80, 999])
    })
    expect(jsonBody(transport.calls('PUT /api/v2/threads/15/issue-order')[0]!)).toEqual({ issue_ids: [80, 999] })
  })
})

describe('disabled and unseeded cache paths', () => {
  it('stays disabled for null thread id without fetching', () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useThreadIssuePages(null), { wrapper })

    expect(result.current.issues).toEqual([])
    expect(result.current.totalCount).toBe(0)
    expect(transport.ledger.requests().filter((request) => request.path.endsWith('/issues'))).toEqual([])
  })

  it('stays disabled when enabled is false without fetching', () => {
    const wrapper = createWrapper()
    const { result } = renderHook(() => useThreadIssuePages(21, { enabled: false }), { wrapper })

    expect(result.current.issues).toEqual([])
    expect(result.current.totalCount).toBe(0)
    expect(transport.calls('GET /api/v2/threads/21/issues')).toEqual([])
  })

  it('toggles and reorders with an empty cache and no-op rollback', async () => {
    const issue = makeIssue({ id: 90, issue_number: '90', status: 'unread' })

    const wrapper = createWrapper()
    const { result: toggle } = renderHook(() => useToggleIssueStatus(90), { wrapper })
    await act(async () => {
      await toggle.current.mutateAsync({ issue, nextStatus: 'read' })
    })
    expect(transport.calls('POST /api/v2/issues/90/read-markers')).toHaveLength(1)
    expect(queryClient.getQueryData(queryKeys.thread.issuePagesAll(90))).toBeUndefined()

    markReadResponses.push({ status: 500, data: { detail: 'toggle fail' } })
    await expect(
      act(async () => toggle.current.mutateAsync({ issue, nextStatus: 'read' })),
    ).rejects.toThrow()
    expect(queryClient.getQueryData(queryKeys.thread.issuePagesAll(90))).toBeUndefined()

    const { result: reorderer } = renderHook(() => useReorderIssues(92), { wrapper })
    await act(async () => {
      await reorderer.current.mutateAsync([902, 903])
    })
    expect(jsonBody(transport.calls('PUT /api/v2/threads/92/issue-order')[0]!)).toEqual({ issue_ids: [902, 903] })

    reorderResponses.push({ status: 500, data: { detail: 'reorder fail' } })
    await expect(act(async () => reorderer.current.mutateAsync([902]))).rejects.toThrow()
  })

  it('patches infinite pages while skipping non-page caches', () => {
    const stale = makeIssue({ id: 100, issue_number: '100', status: 'unread' })
    const updated = makeIssue({ id: 100, issue_number: '100', status: 'read' })
    const thread = cast<Thread>({
      id: 95,
      title: 'T',
      issues_remaining: 0,
      total_issues: 1,
      queue_position: 1,
      status: 'active',
      is_blocked: false,
      blocking_reasons: [],
      created_at: new Date().toISOString(),
    })

    queryClient.setQueryData<Issue[]>(queryKeys.thread.issuePagesAll(95), [stale])
    queryClient.setQueryData<InfiniteData<IssueListResponse>>(queryKeys.thread.issuePages(95), {
      pages: [{ issues: [stale], total_count: 1, page_size: 100, next_page_token: null }],
      pageParams: [null],
    })
    queryClient.setQueryData(
      queryKeys.thread.issuePage(95, { pageToken: null, pageSize: 100 }),
      cast<IssueListResponse>({}),
    )

    applyIssueReadSnapshotToCache(queryClient, { issues: [updated], thread })

    expect(queryClient.getQueryData<Issue[]>(queryKeys.thread.issuePagesAll(95))).toEqual([stale])
    const pages = queryClient.getQueryData<InfiniteData<IssueListResponse>>(
      queryKeys.thread.issuePages(95),
    )
    expect(pages?.pages[0].issues).toEqual([updated])
    expect(queryClient.getQueryData(queryKeys.thread.detail(95))).toEqual(thread)
  })
})
