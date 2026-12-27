/**
 * Request-budget regression for the Thread detail route (#4501).
 *
 * The page owns canonical reading boundaries, the thread detail, connected
 * threads and effective tags. The retired crossover membership request must
 * never run. The closed tag editor must not add the usable-tag catalog request.
 *
 * The owner-scoped graph health read is shared with the other reading surfaces.
 * Two deployment shapes are asserted because the legacy blocking fallback only
 * runs when the canonical evaluator reports `unavailable`:
 * - canonical available: six reads
 * - evaluator unavailable: seven reads
 * Both include the Follow-releases state read (#7406), which is cached per thread.
 */
import { act, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes, useNavigate } from 'react-router-dom'
import type { ReactNode } from 'react'
import { describe, expect, it } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import { BugReportRestoreProvider } from '../contexts/BugReportRestoreContext'
import { setDefaultHttpClient } from '../services/httpClient'
import ThreadDetailView from '../pages/ThreadDetailView'
import {
  createRequestRecorder,
  requestedThreadIds,
  requestCounts,
  type RecordedCall,
  type Responder,
} from './requestRecorder'

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>((promiseResolve) => {
    resolve = promiseResolve
  })
  return { promise, resolve }
}

const THREADS = {
  42: {
    id: 42,
    title: 'Saga',
    issues_remaining: 5,
    queue_position: 1,
    status: 'active',
    total_issues: null,
    notes: null,
    blocking_reasons: [],
    next_unread_issue_number: '1',
  },
  43: {
    id: 43,
    title: 'Monstress',
    issues_remaining: 2,
    queue_position: 2,
    status: 'active',
    total_issues: null,
    notes: null,
    blocking_reasons: [],
    next_unread_issue_number: '1',
  },
}

type BoundaryState = 'available' | 'unavailable'

type BlockingSummary = {
  is_blocked: boolean
  blocking_reasons: string[]
  blocking_dependencies: string[]
}

function boundaryBatch(state: BoundaryState, ids: number[]) {
  const threads: Record<string, { state: BoundaryState }> = {}
  for (const id of ids) threads[id] = { state }
  return { threads, evaluator: state === 'available' ? 'enabled' : 'unavailable' }
}

function makeHandler(state: BoundaryState): Responder {
  return (call: RecordedCall) => {
    if (call.url === '/v2/reading-boundaries') {
      return boundaryBatch(state, requestedThreadIds(call))
    }
    if (call.url === '/v2/reading-graph') {
      return {
        status: 'ok',
        cycles: [],
        cyclic_issue_ids: [],
        affected_lists: [],
        affected_threads: [],
        repairs: [],
        unresolved_reference_count: 0,
        frontier_audit: null,
      }
    }
    if (call.url === '/v2/threads/42') return THREADS[42]
    if (call.url === '/v2/threads/43') return THREADS[43]
    if (call.url === '/v2/threads/42/connections' || call.url === '/v2/threads/43/connections') {
      const id = call.url.includes('/43/') ? 43 : 42
      return { thread_id: id, connected_threads: [] }
    }
    if (call.url === '/v2/reading-order-groups:resolveMemberships') {
      throw new Error('Retired crossover membership request')
    }
    if (call.url === '/v2/tags/effective/threads/42') {
      return { target_type: 'Thread', target_id: 42, direct_tags: [], effective_tags: [] }
    }
    if (call.url === '/v2/tags/effective/threads/43') {
      return { target_type: 'Thread', target_id: 43, direct_tags: [], effective_tags: [] }
    }
    if (call.url === '/v2/tags') return { tags: [] }
    if (call.url === '/v2/threads:explainEligibility') {
      const threads: Record<string, BlockingSummary> = {}
      for (const id of requestedThreadIds(call)) {
        threads[id] = { is_blocked: false, blocking_reasons: [], blocking_dependencies: [] }
      }
      return { threads }
    }
    return {}
  }
}

function renderThread(path = '/thread/42'): ReactNode {
  return (
    <MemoryRouter initialEntries={[path]}>
      <BugReportRestoreProvider>
        <ToastProvider>
          <Routes>
            <Route path="/thread/:id" element={<ThreadDetailView />} />
          </Routes>
        </ToastProvider>
      </BugReportRestoreProvider>
    </MemoryRouter>
  )
}

function NavigateTo43() {
  const navigate = useNavigate()
  return (
    <button type="button" onClick={() => navigate('/thread/43')}>
      open 43
    </button>
  )
}

function renderThreadWithNavigation(): ReactNode {
  return (
    <MemoryRouter initialEntries={['/thread/42']}>
      <BugReportRestoreProvider>
        <ToastProvider>
          <Routes>
            <Route
              path="/thread/:id"
              element={
                <>
                  <ThreadDetailView />
                  <NavigateTo43 />
                </>
              }
            />
          </Routes>
        </ToastProvider>
      </BugReportRestoreProvider>
    </MemoryRouter>
  )
}

function groupsCalls(calls: RecordedCall[]): RecordedCall[] {
  return calls.filter((call) => call.url === '/v2/reading-order-groups:resolveMemberships')
}

/** Drain promise continuations instead of sleeping (#7152); any duplicate read lands inside the drain. */
async function drainSettledWork(rounds = 10): Promise<void> {
  for (let round = 0; round < rounds; round += 1) {
    await act(async () => {
      await Promise.resolve()
    })
  }
}

describe('Thread detail request budget', () => {
  it('unavailable evaluator: cold-loads each read exactly once and skips the closed tag catalog', async () => {
    const { calls, client } = createRequestRecorder(makeHandler('unavailable'))
    setDefaultHttpClient(client)

    const { unmount } = render(renderThread())

    const expectedCounts = {
      'POST /v2/reading-boundaries': 1,
      'GET /v2/threads/42': 1,
      'GET /v2/threads/42/connections': 1,
      'GET /v2/threads/42/release-follow': 1,
      'GET /v2/reading-graph': 1,
      'GET /v2/tags/effective/threads/42': 1,
      'POST /v2/threads:explainEligibility': 1,
    }
    // Wait for the exact settled request set itself (#7152): the graph and
    // effective-tags reads settle downstream of the first batch, so watching
    // one endpoint plus a drain could assert before they land.
    await waitFor(() => expect(requestCounts(calls)).toEqual(expectedCounts))
    await drainSettledWork()

    expect(requestCounts(calls)).toEqual(expectedCounts)
    expect(calls.some((call) => call.url === '/v2/tags')).toBe(false)

    // Warm remount inside the query stale window must reuse the cache.
    unmount()
    const callCount = calls.length
    render(renderThread())
    await screen.findByRole('heading', { name: 'Saga' })
    await drainSettledWork()
    expect(calls).toHaveLength(callCount)
  })

  it('canonical available: six reads, no legacy blocking probe', async () => {
    const { calls, client } = createRequestRecorder(makeHandler('available'))
    setDefaultHttpClient(client)

    render(renderThread())

    const expectedCounts = {
      'POST /v2/reading-boundaries': 1,
      'GET /v2/threads/42': 1,
      'GET /v2/threads/42/connections': 1,
      'GET /v2/threads/42/release-follow': 1,
      'GET /v2/reading-graph': 1,
      'GET /v2/tags/effective/threads/42': 1,
    }
    // Wait for the exact settled request set itself (#7152), as above.
    await waitFor(() => expect(requestCounts(calls)).toEqual(expectedCounts))
    await drainSettledWork()

    expect(requestCounts(calls)).toEqual(expectedCounts)
    expect(calls.some((call) => call.url === '/v2/tags')).toBe(false)
  })

  it('loads each expanded issue cursor once and reuses both pages on warm reopen', async () => {
    const handler = makeHandler('available')
    const { calls, client } = createRequestRecorder((call) => {
      if (call.url === '/v2/threads/42') return { ...THREADS[42], total_issues: 2 }
      if (call.url === '/v2/threads/42/issues') {
        const secondPage = call.params?.page_token === 'next'
        return {
          issues: [{
            id: secondPage ? 422 : 421,
            thread_id: 42,
            issue_number: secondPage ? '2' : '1',
            status: 'unread',
            read_at: null,
            created_at: '2026-11-01T00:00:00Z',
          }],
          total_count: 2,
          page_size: 100,
          next_page_token: secondPage ? null : 'next',
        }
      }
      if (call.url === '/v2/threads/42/creatorCredits') return { thread_id: 42, issues: [] }
      if (call.url === '/v2/tags/effective/threads/42/issues') {
        return { thread_id: 42, issues: [] }
      }
      if (call.url === '/v2/issues/cards') return { items: [] }
      return handler(call)
    })
    setDefaultHttpClient(client)

    render(renderThread())

    const expand = await screen.findByRole('button', { name: 'Expand' })
    expect(calls.some((call) => call.url === '/v2/threads/42/issues')).toBe(false)
    fireEvent.click(expand)
    await screen.findByRole('group', { name: 'Issue #1 in Saga' })
    fireEvent.click(await screen.findByRole('button', { name: 'Load more' }))
    await screen.findByRole('group', { name: 'Issue #2 in Saga' })

    const expectedIssueReads = {
      'GET /v2/threads/42/issues?page_size=100': 1,
      'GET /v2/threads/42/issues?page_size=100&page_token=next': 1,
    }
    const issueReads = () => Object.fromEntries(
      Object.entries(requestCounts(calls)).filter(([key]) => key.includes('/v2/threads/42/issues?')),
    )
    expect(issueReads()).toEqual(expectedIssueReads)

    fireEvent.click(screen.getByRole('button', { name: 'Collapse' }))
    fireEvent.click(await screen.findByRole('button', { name: 'Expand' }))
    await screen.findByRole('group', { name: 'Issue #2 in Saga' })
    expect(issueReads()).toEqual(expectedIssueReads)
  })

  it('reads canonical boundaries in parallel without legacy groups', async () => {
    const threadResponse = deferred<typeof THREADS[42]>()
    const handler = makeHandler('available')
    const { calls, client } = createRequestRecorder((call) => {
      if (call.url === '/v2/threads/42') return threadResponse.promise
      return handler(call)
    })
    setDefaultHttpClient(client)

    render(renderThread())

    await waitFor(() => expect(calls.some((call) => call.url === '/v2/reading-boundaries')).toBe(true))
    expect(calls.some((call) => call.url === '/v2/threads/42')).toBe(true)
    expect(groupsCalls(calls)).toHaveLength(0)

    threadResponse.resolve(THREADS[42])
    await waitFor(() =>
      expect(calls.some((call) => call.url === '/v2/threads/42/connections')).toBe(true),
    )
    expect(groupsCalls(calls)).toHaveLength(0)
  })

  it('route changes preserve thread identity without requesting legacy groups', async () => {
    const { calls, client } = createRequestRecorder(makeHandler('available'))
    setDefaultHttpClient(client)

    render(renderThreadWithNavigation())

    await screen.findByRole('heading', { name: 'Saga' })
    expect(groupsCalls(calls)).toHaveLength(0)
    expect(screen.queryByText('Group 42')).not.toBeInTheDocument()

    screen.getByRole('button', { name: 'open 43' }).click()

    await waitFor(() => expect(screen.getByRole('heading', { name: 'Monstress' })).toBeInTheDocument())
    expect(groupsCalls(calls)).toHaveLength(0)
    expect(screen.queryByText('Group 43')).not.toBeInTheDocument()
    expect(screen.queryByText('Group 42')).not.toBeInTheDocument()
    expect(
      calls.filter((call) => call.url === '/v2/threads/42'),
    ).toHaveLength(1)
    expect(
      calls.filter((call) => call.url === '/v2/threads/43'),
    ).toHaveLength(1)
  })

  it('unknown thread never requests retired crossover membership', async () => {
    const handler = makeHandler('unavailable')
    const { calls, client } = createRequestRecorder((call) => {
      if (call.url === '/v2/threads/999') return Promise.reject(new Error('404'))
      return handler(call)
    })
    setDefaultHttpClient(client)

    render(renderThread('/thread/999'))

    await waitFor(() =>
      expect(screen.getByRole('heading', { name: 'Series Details' })).toBeInTheDocument(),
    )
    expect(screen.getByText('View series information')).toBeInTheDocument()
    expect(groupsCalls(calls)).toHaveLength(0)
    expect(screen.queryByText('Unable to load crossover memberships.')).not.toBeInTheDocument()
  })

  it('malformed series id uses reader-facing terminology', () => {
    const { calls, client } = createRequestRecorder(makeHandler('available'))
    setDefaultHttpClient(client)

    render(renderThread('/thread/invalid'))

    expect(screen.getByRole('heading', { name: 'Series Details' })).toBeInTheDocument()
    expect(screen.getByText('View series information')).toBeInTheDocument()
    expect(screen.getByText('Series not found')).toBeInTheDocument()
    expect(groupsCalls(calls)).toHaveLength(0)
  })
})
