import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { useState, type ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import IssueSeriesNavigation from '../components/IssueSeriesNavigation'
import { issuesApi } from '../services/api-issues'
import type { Issue, IssueListResponse } from '../types'

const list = vi.spyOn(issuesApi, 'list')

function issue(id: number, issueNumber: string, threadId = 42): Issue {
  return {
    id,
    thread_id: threadId,
    issue_number: issueNumber,
    position: id - 100,
    status: 'unread',
    read_at: null,
    created_at: '2026-12-12T00:00:00Z',
  }
}

function page(issues: Issue[], nextPageToken: string | null = null): IssueListResponse {
  return {
    issues,
    total_count: issues.length,
    page_size: 100,
    next_page_token: nextPageToken,
  }
}

function Harness({ initial }: { initial: Issue }) {
  const [current, setCurrent] = useState(initial)
  return (
    <>
      <p data-testid="current-issue">{`${current.id}:${current.issue_number}`}</p>
      <IssueSeriesNavigation
        threadId={42}
        currentIssue={current}
        onSelectIssue={setCurrent}
      />
    </>
  )
}

function renderHarness(initial: Issue) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  return render(<Harness initial={initial} />, { wrapper })
}

beforeEach(() => {
  list.mockReset()
})

describe('IssueSeriesNavigation (#6669)', () => {
  it('moves between exact adjacent issues and stops at both ends', async () => {
    const first = issue(101, '1')
    const second = issue(102, '2')
    const third = issue(103, '3')
    list.mockResolvedValue(page([first, second, third]))

    renderHarness(second)

    expect(await screen.findByRole('button', { name: 'Previous issue #1' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Next issue #3' })).toBeEnabled()

    fireEvent.click(screen.getByRole('button', { name: 'Next issue #3' }))
    expect(screen.getByTestId('current-issue')).toHaveTextContent('103:3')
    expect(screen.getByRole('button', { name: 'Next issue, end of series' })).toBeDisabled()

    fireEvent.click(screen.getByRole('button', { name: 'Previous issue #2' }))
    fireEvent.click(screen.getByRole('button', { name: 'Previous issue #1' }))
    expect(screen.getByTestId('current-issue')).toHaveTextContent('101:1')
    expect(screen.getByRole('button', { name: 'Previous issue, start of series' })).toBeDisabled()
  })

  it('never selects an issue from a neighboring thread', async () => {
    const first = issue(101, '1')
    const second = issue(102, '2')
    const neighboring = issue(999, '99', 7)
    const third = issue(103, '3')
    list.mockResolvedValue(page([first, second, neighboring, third]))

    renderHarness(second)

    const next = await screen.findByRole('button', { name: 'Next issue #3' })
    expect(screen.queryByText(/#99/)).not.toBeInTheDocument()
    fireEvent.click(next)
    expect(screen.getByTestId('current-issue')).toHaveTextContent('103:3')
    expect(screen.queryByText(/999/)).not.toBeInTheDocument()
  })

  it('loads the page containing a deep open issue and its lookahead', async () => {
    const first = issue(101, '1')
    const second = issue(102, '2')
    const third = issue(103, '3')
    const fourth = issue(104, '4')
    list.mockImplementation(async (_threadId, options) => (
      options?.page_token === 'second-page'
        ? page([third, fourth])
        : page([first, second], 'second-page')
    ))

    renderHarness(third)

    expect(await screen.findByRole('button', { name: 'Previous issue #2' })).toBeEnabled()
    expect(screen.getByRole('button', { name: 'Next issue #4' })).toBeEnabled()
    expect(list).toHaveBeenCalledWith(42, { page_size: 100, page_token: 'second-page' })
  })
})
