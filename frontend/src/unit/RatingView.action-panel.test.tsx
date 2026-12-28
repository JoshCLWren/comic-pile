import { affinityInsufficientHistory } from './affinityFixtures'
import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installReadingListTransport, type ReadingListTransport } from './testUtils/readingListTransport'
import { RatingView } from '../pages/RollPage/components/RatingView'
import { ToastProvider } from '../contexts/ToastProvider'
import type { RatingViewData } from '../pages/RollPage/useRatingView'

let transport: ReadingListTransport

beforeEach(() => {
  transport = installReadingListTransport({
    'GET /api/v2/issues/100/affinity': () => ({ data: affinityInsufficientHistory(100) }),
    'GET /api/v2/issues/100/reader-context': () => ({
      data: {
        issue_id: 100,
        series: {
          identity_source: 'unavailable',
          canonical_series_id: null,
          series_name: null,
          average_rating: null,
          ratings_count: 0,
          previous_issue: null,
          recent_ratings: [],
          highest_rating: null,
          lowest_rating: null,
        },
        crossovers: [],
        local_chain: {
          issues: [{
            issue_id: 100,
            issue_number: '3',
            position: 1,
            status: 'unread',
            relation: 'current',
            rating: null,
            crossover_memberships: [],
          }],
          edges: [],
        },
      },
    }),
    'GET /api/v2/issues/100/comicvine': () => ({ data: null }),
    'GET /api/v2/comicvine/issues/100/identity': () => ({
      data: {
        issue_id: 100,
        thread_id: 1,
        thread_title: 'Saga',
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }),
    'GET /api/v2/tags/effective/issues/100': () => ({
      data: { target_type: 'Issue', target_id: 100, direct_tags: [], effective_tags: [] },
    }),
    'POST /api/v2/issues/cards': () => ({ data: { items: [] } }),
  })
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  expect(unhandled).toEqual([])
})

function makeRatingViewData(overrides: Partial<RatingViewData> = {}): RatingViewData {
  const thread = overrides.activeRatingThread ?? {
    id: 1,
    title: 'Saga',
    issues_remaining: 5,
    total_issues: 10,
    issue_number: '3',
    next_issue_number: '4',
    reading_progress: 'in_progress',
    queue_position: 0,
    issue_id: 100,
    next_issue_id: 101,
  }
  return {
    activeRatingThread: thread,
    currentDie: 6,
    rolledResult: 3,
    rating: 3.0,
    predictedDie: 8,
    errorMessage: '',
    rateIsPending: false,
    rerollIsPending: false,
    onUpdateRating: vi.fn(),
    onSubmitRating: vi.fn(),
    onReroll: vi.fn().mockResolvedValue(undefined),
    onCancel: vi.fn(),
    onRefreshThread: vi.fn(),
    readerContext: null,
    isReaderContextLoading: false,
    readerContextError: null,
    ratingViewTopRef: null,
    issuesRemaining: thread.issues_remaining,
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

function ratingView(overrides: Partial<RatingViewData> = {}) {
  return (
    <MemoryRouter>
      <ToastProvider>
        <RatingView data={makeRatingViewData(overrides)} />
      </ToastProvider>
    </MemoryRouter>
  )
}

describe('RatingView action panel (issue #1406)', () => {

  it('primary save remains the dominant hierarchy over Cancel (issue #2347, revised by #3009/#7546)', () => {
    render(ratingView())
    const save = screen.getByRole('button', { name: /mark read & save/i })
    const cancel = screen.getByRole('button', { name: /cancel roll/i })
    // Issue #3009 moved the dominant affirmative fill onto the reserved
    // `--theme-primary-action` role. Issue #7546 removed all-caps button
    // treatment: dominance comes from the solid fill and full row width, and
    // both actions use sentence case.
    const primary = save.classList.contains('bg-[var(--theme-primary-action)]')
    const cancelIsDemoted =
      cancel.classList.contains('bg-[var(--theme-bg-panel)]') &&
      !cancel.classList.contains('bg-[var(--theme-primary-action)]')
    expect(primary).toBe(true)
    expect(cancelIsDemoted).toBe(true)
    expect(save.classList.contains('w-full')).toBe(true)
    expect(save.className).not.toMatch(/uppercase/)
    expect(cancel.className).not.toMatch(/uppercase/)
    expect(cancel.className).not.toContain('rose')
  })

  it.each([
    [4.5, 6, 4, 'Moves this series to the front of My Comics. Your next die gets smaller.'],
    [2, 6, 8, 'Moves this series beyond the next roll range. Your next die gets bigger.'],
    [2, 20, 20, 'Moves this series beyond the next roll range. Your next die stays the same size.'],
  ] as const)('describes the exact rated issue and next roll for a %s rating', (value, current, predicted, consequence) => {
    render(ratingView({ rating: value, currentDie: current, predictedDie: predicted }))
    expect(screen.getByRole('slider')).toHaveAccessibleDescription(expect.stringContaining(
      `Rate Saga #3 to finish. ${consequence}`,
    ))
  })

  it('shows dN → dM die consequence', () => {
    render(ratingView({ currentDie: 6, predictedDie: 4 }))
    expect(screen.getByText('d6 → d4')).toBeInTheDocument()
    expect(screen.queryByText('More focused next roll')).not.toBeInTheDocument()
  })

  it('shows step-up consequence for rating below threshold', () => {
    render(ratingView({ currentDie: 6, predictedDie: 8, rating: 3.0 }))
    expect(screen.getByText('d6 → d8')).toBeInTheDocument()
    expect(screen.queryByText('More variety next roll')).not.toBeInTheDocument()
  })

  it('shows step-down consequence for rating at or above threshold', () => {
    render(ratingView({ currentDie: 6, predictedDie: 4, rating: 4 }))
    expect(screen.getByText('d6 → d4')).toBeInTheDocument()
    expect(screen.queryByText('More focused next roll')).not.toBeInTheDocument()
  })

  it('shows boundary die same when rating is neutral', () => {
    render(ratingView({ currentDie: 6, predictedDie: 6, rating: 3.0 }))
    expect(screen.getByText('d6 → d6')).toBeInTheDocument()
    expect(screen.queryByText('Die stays the same')).not.toBeInTheDocument()
  })

  it('primary action shows Mark read & save for multi-issue thread', () => {
    render(ratingView({ issuesRemaining: 5 }))
    expect(screen.getByRole('button', { name: /mark read & save/i })).toBeInTheDocument()
  })

  it('primary action shows Mark read & complete for last issue', () => {
    render(ratingView({
      activeRatingThread: {
        id: 1, title: 'Saga', issues_remaining: 1, total_issues: 10,
        issue_number: '10', next_issue_number: null, reading_progress: 'in_progress',
        queue_position: 0,
        issue_id: 100, next_issue_id: null,
      },
    }))
    expect(screen.getByRole('button', { name: /mark read & complete/i })).toBeInTheDocument()
  })

  it('last issue banner is displayed', () => {
    render(ratingView({
      activeRatingThread: {
        id: 1, title: 'Saga', issues_remaining: 1, total_issues: 10,
        issue_number: '10', next_issue_number: null, reading_progress: 'in_progress',
        queue_position: 0,
        issue_id: 100, next_issue_id: null,
      },
    }))
    expect(screen.getByText(/This is the last issue in the series/)).toBeInTheDocument()
  })

  it('save button is disabled while rateIsPending', () => {
    render(ratingView({ rateIsPending: true }))
    const save = screen.getByRole('button', { name: /saving/i })
    expect(save).toBeDisabled()
  })

  it('Roll again is disabled while rerollIsPending', () => {
    render(ratingView({ rerollIsPending: true }))
    const reroll = screen.getByRole('button', { name: /rolling/i })
    expect(reroll).toBeDisabled()
  })

  it('cancel stays enabled while a rating save is pending outside manual mode', () => {
    // Cancel is a local browser-selection clear (#6493/#4340): no server
    // dismissal is ever in flight, so nothing disables it in the roll flow.
    render(ratingView({ rateIsPending: true }))
    const cancel = screen.getByRole('button', { name: /cancel roll/i })
    expect(cancel).toBeEnabled()
  })

  it('invokes callbacks on save, roll again, and cancel', async () => {
    const onUpdateRating = vi.fn()
    const onSubmitRating = vi.fn()
    const onReroll = vi.fn().mockResolvedValue(undefined)
    const onCancel = vi.fn()
    const user = userEvent.setup()
    render(ratingView({ onUpdateRating, onSubmitRating, onReroll, onCancel }))

    fireEvent.change(screen.getByRole('slider'), { target: { value: '4' } })
    expect(onUpdateRating).toHaveBeenCalledWith('4')

    await user.click(screen.getByRole('button', { name: /mark read & save/i }))
    expect(onSubmitRating).toHaveBeenCalledWith(false)

    const snooze = screen.getByRole('button', { name: 'Snooze & roll again' })
    expect(snooze).toHaveAccessibleDescription('This series stays out of rolls until tomorrow.')
    await user.click(snooze)
    expect(onReroll).toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: /cancel roll/i }))
    expect(onCancel).toHaveBeenCalled()
  })

  it('keyboard range input is accessible', () => {
    render(ratingView())
    const slider = screen.getByRole('slider')
    expect(slider).toHaveAttribute('min', '0.5')
    expect(slider).toHaveAttribute('max', '5.0')
    expect(slider).toHaveAttribute('step', '0.5')
    expect(slider).toHaveAttribute('aria-label', 'Rating from 0.5 to 5.0 in steps of 0.5')
  })

  it('shows error message when present', () => {
    render(ratingView({ errorMessage: 'Network error' }))
    expect(screen.getByRole('alert')).toHaveTextContent('Network error')
  })

  it('rating value display reflects current rating', () => {
    render(ratingView({ rating: 4.5 }))
    expect(screen.getByText('4.5')).toBeInTheDocument()
  })

  it('slider fill reflects the current rating value', () => {
    const { rerender } = render(ratingView({ rating: 0.5 }))
    const slider = screen.getByRole('slider')
    expect(slider.style.getPropertyValue('--slider-fill')).toBe('0%')

    rerender(ratingView({ rating: 5.0 }))
    expect(screen.getByRole('slider').style.getPropertyValue('--slider-fill')).toBe('100%')

    rerender(ratingView({ rating: 2.75 }))
    expect(screen.getByRole('slider').style.getPropertyValue('--slider-fill')).toBe('50%')
  })
})
