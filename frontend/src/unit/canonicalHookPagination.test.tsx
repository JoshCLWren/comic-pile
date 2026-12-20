import { renderHook, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { PropsWithChildren } from 'react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useThreadIssuesForDependency } from '../hooks/useDependencies'
import { useThreadIssuePages } from '../hooks/useThreadIssues'
import { issuesApi } from '../services/api-issues'
import type { Issue, IssueListResponse } from '../types'

const SUPPORTED_ISSUE_PAGES = 100

function createWrapper() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return function Wrapper({ children }: PropsWithChildren) {
    return <QueryClientProvider client={client}>{children}</QueryClientProvider>
  }
}

const firstIssue: Issue = {
  id: 1, thread_id: 7, issue_number: '1', position: 1, status: 'unread',
  read_at: null, created_at: '2026-01-01T00:00:00Z',
}
const secondIssue: Issue = { ...firstIssue, id: 2, issue_number: '2', position: 2 }

function issuePage(
  issues: Issue[],
  next_page_token: string | null,
  total_count = issues.length,
): IssueListResponse {
  return { issues, total_count, page_size: 100, next_page_token }
}

describe('canonical hook pagination', () => {
  afterEach(() => vi.restoreAllMocks())

  it('drains unread dependency issues using the same filter and opaque cursor on every page', async () => {
    const list = vi.fn()
      .mockResolvedValueOnce(issuePage([firstIssue], 'opaque-next'))
      .mockResolvedValueOnce(issuePage([secondIssue], null))
    const { result } = renderHook(
      () => useThreadIssuesForDependency(7, true, { list }),
      { wrapper: createWrapper() },
    )
    await waitFor(() => expect(result.current.data).toEqual([firstIssue, secondIssue]))
    expect(list).toHaveBeenCalledTimes(2)
    expect(list).toHaveBeenNthCalledWith(1, 7, { status: 'unread', page_size: 100 })
    expect(list).toHaveBeenNthCalledWith(2, 7, { status: 'unread', page_size: 100, page_token: 'opaque-next' })
  })

  it('preserves repeated-token termination without requesting the token twice', async () => {
    const list = vi.fn()
      .mockResolvedValueOnce(issuePage([firstIssue], 'repeat'))
      .mockResolvedValueOnce(issuePage([secondIssue], 'repeat'))
    const { result } = renderHook(
      () => useThreadIssuesForDependency(7, true, { list }),
      { wrapper: createWrapper() },
    )
    await waitFor(() => expect(result.current.data).toEqual([firstIssue, secondIssue]))
    expect(list).toHaveBeenCalledTimes(2)
  })

  it('loads the full supported 10,000-issue unread collection across 100 pages', async () => {
    let count = 0
    const list = vi.fn(async () => {
      count += 1
      const issues = Array.from({ length: 100 }, (_, index) => ({
        ...firstIssue,
        id: (count - 1) * 100 + index + 1,
        position: (count - 1) * 100 + index + 1,
      }))
      return issuePage(
        issues,
        count < SUPPORTED_ISSUE_PAGES ? String(count) : null,
        10_000,
      )
    })
    const { result } = renderHook(
      () => useThreadIssuesForDependency(7, true, { list }),
      { wrapper: createWrapper() },
    )
    await waitFor(() => expect(result.current.data).toHaveLength(10_000))
    expect(result.current.isError).toBe(false)
    expect(list).toHaveBeenCalledTimes(SUPPORTED_ISSUE_PAGES)
  })


  it('fails a capped unread issue collection instead of exposing incomplete data', async () => {
    let count = 0
    const list = vi.fn(async () => issuePage([firstIssue], String(++count)))
    const { result } = renderHook(
      () => useThreadIssuesForDependency(7, true, { list }),
      { wrapper: createWrapper() },
    )
    await waitFor(() => expect(result.current.isError).toBe(true))
    expect(result.current.data).toBeUndefined()
    expect(list).toHaveBeenCalledTimes(SUPPORTED_ISSUE_PAGES)
  })


  it('pages thread issues through the shared paginator with repeated-token protection', async () => {
    const list = vi.spyOn(issuesApi, 'list')
      .mockResolvedValueOnce(issuePage([firstIssue], 'repeat'))
      .mockResolvedValueOnce(issuePage([secondIssue], 'repeat'))
    const { result } = renderHook(() => useThreadIssuePages(7), { wrapper: createWrapper() })
    await waitFor(() => expect(result.current.issues).toEqual([firstIssue]))
    expect(result.current.isPending).toBe(false)
    await result.current.fetchNextPage()
    await waitFor(() => expect(result.current.issues).toEqual([firstIssue, secondIssue]))
    expect(result.current.hasNextPage).toBe(false)
    expect(list).toHaveBeenCalledTimes(2)
    expect(list).toHaveBeenNthCalledWith(1, 7, { page_size: 100 })
    expect(list).toHaveBeenNthCalledWith(2, 7, { page_size: 100, page_token: 'repeat' })
    await result.current.fetchNextPage()
    expect(list).toHaveBeenCalledTimes(2)
  })
})
