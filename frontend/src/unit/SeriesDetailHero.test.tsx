import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ToastProvider } from '../contexts/ToastProvider'
import SeriesDetailHero from '../pages/SeriesDetailHero'
import { threadsApi } from '../services/api-threads'

function testWrapper({ children }: { children: React.ReactNode }) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  })
  return (
    <QueryClientProvider client={client}>
      <ToastProvider>
        <MemoryRouter>{children}</MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>
  )
}

afterEach(() => {
  vi.restoreAllMocks()
})

function renderHero(overrides: Partial<Parameters<typeof SeriesDetailHero>[0]> = {}) {
  const onEdit = vi.fn()
  const props = {
    threadId: 42,
    title: 'Saga',
    status: 'active',
    coverImageUrl: 'https://comicvine.gamespot.com/a/uploads/scale_medium/saga-1.jpg',
    lastRating: 4.5,
    readCount: 8,
    totalIssues: 12,
    percentage: 67,
    progressStatus: 'known' as const,
    nextIssueNumber: '9',
    issuesRemaining: 4,
    onEdit,
    ...overrides,
  }
  return { onEdit, ...render(<SeriesDetailHero {...props} />, { wrapper: testWrapper }) }
}

describe('SeriesDetailHero', () => {
  it('leads with the real cover, title, progress and next available issue', () => {
    renderHero()

    expect(screen.getByTestId('series-detail-hero')).toBeInTheDocument()
    expect(screen.getByTestId('series-detail-hero-cover')).toHaveAttribute('data-testid', 'series-detail-hero-cover')
    expect(screen.getByRole('heading', { level: 1, name: 'Saga' })).toBeInTheDocument()
    expect(screen.getByText('67% complete')).toBeInTheDocument()
    expect(screen.getByText(/8 issues of 12 issues read/)).toBeInTheDocument()
    expect(screen.getByText('Next issue #9')).toBeInTheDocument()
    expect(screen.getByText('Last rating 4.5/5')).toBeInTheDocument()
    expect(screen.queryByText('Series 42')).not.toBeInTheDocument()
    expect(screen.queryByText(/Series 42/)).not.toBeInTheDocument()
  })

  it('keeps the existing Queue breadcrumb and Edit affordance', () => {
    const { onEdit } = renderHero()

    expect(screen.getByRole('link', { name: /my comics/i })).toHaveAttribute('href', '/queue')
    screen.getByRole('button', { name: 'Edit' }).click()
    expect(onEdit).toHaveBeenCalledTimes(1)
  })

  it('shows a truthful fallback when no confirmed cover or next issue exists', () => {
    renderHero({
      coverImageUrl: null,
      nextIssueNumber: null,
      readCount: null,
      totalIssues: null,
      percentage: null,
      progressStatus: 'inconsistent',
    })

    expect(screen.getByTestId('series-detail-hero-cover-placeholder')).toBeInTheDocument()
    expect(screen.queryByText(/Next issue/)).not.toBeInTheDocument()
    expect(screen.getByText('Inconsistent')).toBeInTheDocument()
    expect(screen.getByText(/4 issues remaining/)).toBeInTheDocument()
  })

  it.each(['untracked', 'empty'] as const)('does not mislabel %s progress as inconsistent', (progressStatus) => {
    renderHero({ readCount: null, totalIssues: null, percentage: null, progressStatus })
    expect(screen.queryByText('Inconsistent')).not.toBeInTheDocument()
    expect(screen.getAllByText(progressStatus === 'empty' ? 'No issues yet' : 'Progress unavailable').length).toBeGreaterThan(0)
  })

  it('labels empty progress in the progress row and the summary line', () => {
    renderHero({ readCount: null, totalIssues: null, percentage: null, progressStatus: 'empty' })
    expect(screen.getByText('No issues yet').tagName).toBe('SPAN')
    expect(screen.getByText('No tracked issues')).toBeInTheDocument()
  })

  it('omits the rating and uses singular remaining wording', () => {
    renderHero({ lastRating: null, nextIssueNumber: null, issuesRemaining: 1 })
    expect(screen.queryByText(/Last rating/)).not.toBeInTheDocument()
    expect(screen.queryByText(/Series 42/)).not.toBeInTheDocument()
    // No empty metadata row when there is no rating.
    expect(screen.queryByText(/Last rating/)).not.toBeInTheDocument()
    expect(screen.getByText('1 issue remaining')).toBeInTheDocument()
  })
})

describe('series Stop reading (#6746)', () => {
  it('opens the one shared confirmation from the Thread header', async () => {
    renderHero()

    await userEvent.setup().click(screen.getByRole('button', { name: 'Stop reading Saga' }))

    expect(screen.getByRole('dialog', { name: 'Stop reading this series' })).toBeInTheDocument()
  })
})

describe('series Resume reading (#7726)', () => {
  it('shows Resume reading and never Stop reading for a stopped series', () => {
    renderHero({ status: 'excluded' })

    expect(screen.getByRole('button', { name: 'Resume reading Saga' })).toHaveTextContent('Resume reading')
    expect(screen.queryByRole('button', { name: /Stop reading/ })).not.toBeInTheDocument()
  })

  it('resumes through the canonical endpoint and shows a toast', async () => {
    const resume = vi.spyOn(threadsApi, 'resumeReadingSeries').mockResolvedValue({
      thread_id: 42,
      removed_scopes: ['volume'],
      volume_exclusion_retained: false,
      restored_thread_ids: [42],
      list_skips_preserved: true,
    })
    renderHero({ status: 'excluded' })

    await userEvent.setup().click(screen.getByRole('button', { name: 'Resume reading Saga' }))

    await waitFor(() => expect(resume).toHaveBeenCalledWith({ thread_id: 42 }))
    expect(await screen.findByTestId('toast-notification')).toHaveTextContent(
      'Resumed "Saga" at the top of My Comics.',
    )
  })
})
