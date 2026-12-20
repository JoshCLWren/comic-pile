import { render, screen, within } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { RatingView } from '../pages/RollPage/components/RatingView'
import { ToastProvider } from '../contexts/ToastProvider'
import { cast } from '../utils/cast'
import type { RatingViewData } from '../pages/RollPage/useRatingView'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'

let transport: ReadingListTransport

beforeEach(() => {
  transport = installReadingListTransport({})
})

const callbacks = {
  onUpdateRating: vi.fn(),
  onSubmitRating: vi.fn(),
  onSnooze: vi.fn(),
  onCancel: vi.fn(),
  onRefreshThread: vi.fn(),
}

function makeRatingViewData(overrides: Partial<RatingViewData> = {}): RatingViewData {
  return {
    activeRatingThread: cast<RatingViewData['activeRatingThread']>({
      id: 1,
      title: 'Ultimate X-Men',
      issues_remaining: 4,
      total_issues: 12,
      issue_number: '11',
      next_issue_number: '12',
    }),
    currentDie: 6,
    rolledResult: 2,
    rating: 4,
    predictedDie: 4,
    errorMessage: '',
    rateIsPending: false,
    snoozeIsPending: false,
    onUpdateRating: callbacks.onUpdateRating,
    onSubmitRating: callbacks.onSubmitRating,
    onSnooze: callbacks.onSnooze,
    onCancel: callbacks.onCancel,
    onRefreshThread: callbacks.onRefreshThread,
    readerContext: null,
    isReaderContextLoading: false,
    readerContextError: null,
    ratingViewTopRef: null,
    issuesRemaining: 4,
    readingContextRequested: false,
    readingBoundariesRequested: false,
    readingOrders: [],
    connectedThreads: [],
    onShowContext: vi.fn(),
    onShowBoundaries: vi.fn(),
    readingOrdersIsLoading: false,
    readingOrdersError: null,
    connectedThreadsIsLoading: false,
    connectedThreadsError: null,
    ...overrides,
  }
}

function renderRatingView(overrides: Partial<RatingViewData> = {}) {
  render(
    <MemoryRouter>
      <ToastProvider>
        <RatingView data={makeRatingViewData(overrides)} />
      </ToastProvider>
    </MemoryRouter>,
  )
}

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  vi.restoreAllMocks()
  expect(unhandled).toEqual([])
})

describe('RatingView copy comic reference', () => {
  it('copies the series title and active issue number without a hash', async () => {
    const user = userEvent.setup()
    const writeText = vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValue(undefined)

    renderRatingView()
    const copyButton = screen.getByRole('button', { name: 'Copy Ultimate X-Men 12' })
    await user.click(copyButton)

    expect(writeText).toHaveBeenCalledWith('Ultimate X-Men 12')
    // Issue #3009 demotes the copy utility to sentence case, so the
    // success state reads 'Copied' rather than an uppercase eyebrow label.
    expect(screen.getByText('Copied')).toBeInTheDocument()
    expect(copyButton.getAttribute('aria-label')).toBe('Copy Ultimate X-Men 12')
    expect(copyButton.className).toContain('min-h-9')
  })

  it('shows a failure state when clipboard writing fails', async () => {
    const user = userEvent.setup()
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValue(new Error('clipboard denied'))

    renderRatingView()
    await user.click(screen.getByRole('button', { name: 'Copy Ultimate X-Men 12' }))

    expect(screen.getByText(/Copy failed/)).toBeInTheDocument()
    expect(screen.getByText('Retry')).toBeInTheDocument()
    expect(screen.getByText(/Copy failed/).getAttribute('role')).toBe('status')
  })

  it('is visually colocated with the rating controls on the post-roll surface', async () => {
    renderRatingView()

    const decisionCard = screen.getByTestId('decision-card')
    const copyButton = within(decisionCard).getByRole('button', { name: 'Copy Ultimate X-Men 12' })
    const ratingActions = screen.getByTestId('rating-actions')

    expect(decisionCard.contains(copyButton)).toBe(true)
    expect(decisionCard.contains(ratingActions)).toBe(true)

    // Old placement in the Comic pillar is removed
    const comicControls = screen.getByTestId('comic-header-controls')
    expect(within(comicControls).queryByRole('button', { name: /Copy/i })).not.toBeInTheDocument()
    expect(comicControls.textContent).not.toMatch(/Copy title/)
  })

  it('names the die that produced the roll, not the live die moving during save (#7626)', () => {
    renderRatingView({
      // The rate write has already moved the live die to d12, while the
      // result being saved was rolled on d20.
      currentDie: 12,
      activeRatingThread: cast<RatingViewData['activeRatingThread']>({
        id: 1,
        title: 'Ultimate X-Men',
        issues_remaining: 4,
        total_issues: 12,
        issue_number: '11',
        next_issue_number: '12',
        queue_position: 3,
        last_rolled_result: 20,
        last_rolled_die_size: 20,
      }),
    })

    const result = screen.getByTestId('comic-roll-result')
    expect(result).toHaveTextContent('Rolled 20 of d20')
    expect(result).not.toHaveTextContent('d12')
  })

  it('remains keyboard accessible and shows retry after failure', async () => {
    const user = userEvent.setup()
    vi.spyOn(navigator.clipboard, 'writeText').mockRejectedValueOnce(new Error('clipboard denied'))

    renderRatingView()
    const copyButton = screen.getByRole('button', { name: 'Copy Ultimate X-Men 12' })

    copyButton.focus()
    expect(document.activeElement).toBe(copyButton)

    await user.keyboard('{Enter}')
    expect(screen.getByText('Retry')).toBeInTheDocument()

    // Retry succeeds — aria-label stays "Copy …" even when button text is "Retry"
    vi.spyOn(navigator.clipboard, 'writeText').mockResolvedValueOnce(undefined)
    await user.click(screen.getByRole('button', { name: 'Copy Ultimate X-Men 12' }))
    // Issue #3009 demotes the copy utility to sentence case, so the
    // success state reads 'Copied' rather than an uppercase eyebrow label.
    expect(screen.getByText('Copied')).toBeInTheDocument()
  })
})