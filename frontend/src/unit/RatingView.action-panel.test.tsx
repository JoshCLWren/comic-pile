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
  it('Cancel uses demoted tertiary styling that does not rival the primary save', () => {
    render(ratingView())
    const cancel = screen.getByRole('button', { name: /cancel roll/i })
    const reroll = screen.getByRole('button', { name: /roll again/i })
    // Issue #3009 replaces Cancel's one-off tertiary treatment with the shared
    // secondary peer class, so the peers are now literally identical rather
    // than merely similar. Cancel used to be the only transparent peer.
    expect(cancel.className).toBe(reroll.className)
    expect(cancel.className).toContain('border-[var(--theme-border)]')
    expect(cancel.className).toContain('bg-[var(--theme-bg-panel)]')
    // Demotion comes from the flat surface, not from an accent fill and not from
    // the primary's uppercase treatment. The old contract also demanded
    // `bg-transparent` plus muted text, which made a neutral control borrow an
    // accent meaning the Night Shift visual grammar reserves for status/domain.
    expect(cancel.className).not.toMatch(/uppercase/)
    expect(cancel.className).not.toContain('theme-primary-action')
    expect(cancel.className).not.toContain('theme-continuity-accent')
    expect(cancel.className).not.toContain('theme-danger')
    expect(cancel.className).not.toContain('rose')
    expect(cancel.className).not.toContain('focus:ring-rose-500')
  })

  it('Roll again remains neutral styling', () => {
    render(ratingView())
    const reroll = screen.getByRole('button', { name: /roll again/i })
    expect(reroll.className).toContain('border-[var(--theme-border)]')
    expect(reroll.className).toContain('bg-[var(--theme-bg-panel)]')
    // Issue #3009 replaces the raw `text-stone-300` palette utility with the
    // semantic text token so the neutral label stays readable in every theme.
    expect(reroll.className).toContain('text-[var(--theme-text-primary)]')
    expect(reroll.className).not.toMatch(/\bstone-\d/)
    expect(reroll.className).not.toContain('theme-comic-accent')
    expect(reroll.className).not.toContain('theme-danger')
    expect(reroll.className).not.toContain('theme-continuity-accent')
  })

  it('Roll again and Cancel are equal width (both flex-1)', () => {
    render(ratingView())
    const reroll = screen.getByRole('button', { name: /roll again/i })
    const cancel = screen.getByRole('button', { name: /cancel roll/i })
    expect(reroll.className).toContain('flex-1')
    expect(cancel.className).toContain('flex-1')
  })

  it('primary save remains the dominant hierarchy over Cancel (issue #2347, revised by #3009 and #7546)', () => {
    render(ratingView())
    const save = screen.getByRole('button', { name: /mark read & save/i })
    const cancel = screen.getByRole('button', { name: /cancel roll/i })
    // Issue #3009 moves the dominant affirmative fill off the comic-identity
    // accent and onto the reserved `--theme-primary-action` role. Issue #7546
    // then removed the uppercase letter-spaced label the approved look-and-feel
    // rejects: the primary is sentence case at the 16px body size, so the
    // hierarchy this test protects now comes only from the single accent fill,
    // the full row width and the heavier weight that Cancel does not have.
    const primary = save.classList.contains('bg-[var(--theme-primary-action)]')
    const cancelIsDemoted =
      cancel.classList.contains('bg-[var(--theme-bg-panel)]') &&
      !cancel.classList.contains('bg-[var(--theme-primary-action)]')
    expect(primary).toBe(true)
    expect(cancelIsDemoted).toBe(true)
    expect(save.classList.contains('w-full')).toBe(true)
    expect(save.className).toContain('text-base')
    expect(save.className).not.toMatch(/uppercase/)
    expect(save.className).not.toMatch(/tracking-/)
    expect(cancel.className).not.toMatch(/uppercase/)
    expect(cancel.className).not.toContain('rose')
  })

  it('keeps every Roll action label at or above the 13px readable floor (#7546)', () => {
    render(ratingView())
    // The approved look-and-feel (#7496) forbids type below 13px anywhere on
    // the Roll screen, so no action label may fall back to the 12px `text-xs`
    // step; supporting copy uses the 16px body size instead.
    const labels = [/mark read & save/i, /snooze & roll again/i, /cancel roll/i, /roll again/i]
    for (const label of labels) {
      const button = screen.getByRole('button', { name: label })
      expect(button.className, label.source).not.toMatch(/(?<![\w-])text-xs(?![\w-])/)
    }
    expect(screen.getByText('This series stays out of rolls until tomorrow.').className).toContain('text-base')
  })

  it.each([
    [4.5, 6, 4, 'Moves this series to the front of the queue. Your next die gets smaller.'],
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

  it('rating actions container does not use sticky/fixed positioning (layout is normal flow)', () => {
    render(ratingView())
    const actions = screen.getByTestId('rating-actions')
    expect(actions.className).not.toContain('sticky')
    expect(actions.className).not.toContain('bottom-0')
    expect(actions.className).toContain('border-t')
    expect(actions.className).toContain('surface-glass')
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

  it('high rating uses personal accent color', () => {
    render(ratingView({ rating: 4.0 }))
    const value = screen.getByText('4.0')
    expect(value.className).toContain('text-[var(--theme-personal-accent)]')
  })

  it('low rating uses danger color', () => {
    render(ratingView({ rating: 1.5 }))
    const value = screen.getByText('1.5')
    expect(value.className).toContain('text-[var(--theme-danger)]')
  })

  it('below-average rating uses warning color', () => {
    render(ratingView({ rating: 2.5 }))
    const value = screen.getByText('2.5')
    expect(value.className).toContain('text-[var(--theme-warning)]')
  })

  it('middling rating uses comic accent color', () => {
    render(ratingView({ rating: 3.5 }))
    const value = screen.getByText('3.5')
    expect(value.className).toContain('text-[var(--theme-comic-accent)]')
  })

  it('perfect rating uses personal accent color', () => {
    render(ratingView({ rating: 5.0 }))
    const value = screen.getByText('5.0')
    expect(value.className).toContain('text-[var(--theme-personal-accent)]')
  })

  it('rating value is the dominant text size', () => {
    render(ratingView({ rating: 4.5 }))
    const value = screen.getByText('4.5')
    expect(value.className).toContain('text-5xl')
  })

  it('slider has rating-slider class for custom styling', () => {
    render(ratingView())
    const slider = screen.getByRole('slider')
    expect(slider.className).toContain('rating-slider')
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

  it('secondary actions wrap so peers reflow instead of squeezing on one row (issue #3009)', () => {
    render(ratingView())
    const secondary = screen.getByTestId('rating-secondary-actions')
    // Issue #3009 reverses the earlier single-row requirement: holding all three
    // peers on one non-wrapping row is what squeezed `Cancel roll` against its
    // button edges at supported widths. Wrapping plus a shared minimum width is
    // the reported fix, and rendered containment is covered by the #2350 and
    // #2942 Chromium reflow suites.
    expect(secondary.className).toContain('flex')
    expect(secondary.className).toContain('flex-wrap')
    expect(secondary.className).toContain('gap-2')
  })

  it('secondary action buttons have equal flex weight', () => {
    render(ratingView())
    const reroll = screen.getByRole('button', { name: /roll again/i })
    const cancel = screen.getByRole('button', { name: /cancel roll/i })
    expect(reroll.className).toContain('flex-1')
    expect(cancel.className).toContain('flex-1')
    // Issue #3009 replaces the old "no min width at all" expectation with one
    // shared standard-scale minimum width. The arbitrary `min-w-[7.5rem]` value
    // is still rejected: the visual grammar prefers the standard spacing scale.
    expect(reroll.className).toContain('min-w-28')
    expect(cancel.className).toContain('min-w-28')
    expect(reroll.className).not.toContain('min-w-\\[7.5rem\\]')
    expect(cancel.className).not.toContain('min-w-\\[7.5rem\\]')
  })
})
