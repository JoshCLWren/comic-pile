import { fireEvent, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { installReadingListTransport, jsonBody, type ReadingListTransport } from './testUtils/readingListTransport'
import type { HandlerMap } from '../test/network-budget/requestLedger'
import type { IssueCard } from '../services/issueCardsApi'
import QueueThreadCard from '../pages/QueuePage/QueueThreadCard'
import { ToastProvider } from '../contexts/ToastContext'
import { PositionMenuProvider } from '../contexts/PositionMenuProvider'
import type { BlockingDependency, ThreadListItem } from '../types'
import type { components } from '../generated/openapi'
import { createMockThread, renderCard } from './queueThreadCardTestUtils'
type ComicVineMappingHealth = components['schemas']['ComicVineMappingHealth']

let transport: ReadingListTransport
let servedCards: IssueCard[]

beforeEach(() => {
  servedCards = [{
    issue_id: 70,
    thread_id: 1,
    thread_title: 'Test Thread',
    issue_number: '1',
    status: 'unread',
    rating: null,
    mapping_state: 'unmapped',
    has_confirmed_identity: false,
    cover_image_url: null,
  }]
  const handlers: HandlerMap = {
    'GET /api/v2/threads/1/issues': () => ({
      data: {
        issues: [{ id: 70, thread_id: 1, issue_number: '1', status: 'unread', read_at: null, created_at: 'now' }],
        next_page_token: null,
        total_count: 1,
        page_size: 100,
      },
    }),
    'GET /api/v2/issues/70/comicvine': () => ({ data: null }),
    'GET /api/v2/comicvine/issues/70/identity': () => ({
      data: {
        issue_id: 70,
        thread_id: 1,
        thread_title: 'Test Thread',
        has_confirmed_identity: false,
        comicvine_issue_id: null,
        confirmed_mappings: [],
        candidate_mappings: [],
        has_unresolved: false,
      },
    }),
    'GET /api/v2/tags/effective/issues/70': () => ({
      data: { target_type: 'Issue', target_id: 70, direct_tags: [], effective_tags: [] },
    }),
    'GET /api/v2/comicvine/search/series': () => ({
      data: {
        query: 'Test Thread',
        results: [{
          comicvine_volume_id: 42,
          name: 'Stormwatch',
          publisher: 'WildStorm',
          start_year: 1993,
          issue_count: 12,
          site_detail_url: null,
          image_url: null,
        }],
        total_available: 1,
        offset: 0,
        limit: 20,
        has_more: false,
        next_offset: null,
      },
    }),
    'GET /api/v2/comicvine/series/42/issues': () => ({
      data: {
        comicvine_volume_id: 42,
        series_name: 'Stormwatch',
        issues: [{
          comicvine_issue_id: 36956,
          issue_number: '1',
          name: 'Issue One',
          cover_date: null,
          store_date: null,
          image_url: null,
          site_detail_url: null,
        }],
      },
    }),
    'POST /api/v2/seriesMappings:preview': () => ({
      data: {
        preview_token: 'tok',
        scope: { status: 'available', scope_key: 'k', origin_issue_id: 70, series_label: 'Stormwatch', basis: null },
        provider_series: {
          id: '42', name: 'Stormwatch', publisher: 'WildStorm', start_year: 1993,
          count_of_issues: 12, site_detail_url: null, image: null,
        },
        counts: {
          already_confirmed: 0, safe_exact_match: 1, needs_review_ambiguous: 0,
          needs_review_conflict: 0, unresolved: 0, excluded_special: 0,
        },
        rows: [{
          row_id: 'issue:70',
          issue_id: 70,
          issue_number: '1',
          title: 'Issue One',
          classification: 'safe_exact_match',
          thread_id: 1,
          thread_title: 'Test Thread',
          current_mapping_status: null,
          proposed_mapping: true,
          default_selected: true,
          reason: null,
        }],
        issued_at: 1700000000,
        expires_at: null,
      },
    }),
    'POST /api/v2/series-mapping-commits': () => ({
      data: {
        idempotency_key: 'k',
        confirmed_issue_ids: [70],
        already_confirmed_issue_ids: [],
        needs_review_issue_ids: [],
        hydration_queued_issue_ids: [70],
        series_mapping: {
          provider: 'comicvine',
          external_id: '42',
          status: 'confirmed',
          evidence_source: 'user_series_confirmation',
        },
      },
    }),
    'POST /api/v2/issues/cards': (request) => {
      const body = jsonBody<{ issue_ids: number[] }>(request)
      return { data: { items: servedCards.filter((card) => body.issue_ids.includes(card.issue_id)) } }
    },
  }
  transport = installReadingListTransport(handlers)
})

afterEach(() => {
  const unhandled = transport.ledger.unhandled()
  transport.restore()
  sessionStorage.removeItem('comic-pile:queue-focus-thread')
  expect(unhandled).toEqual([])
})

async function openActionMenu(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole('button', { name: 'Series actions' }))
  return screen.findByRole('menu')
}

describe('QueueThreadCard', () => {
  beforeEach(() => {
    vi.clearAllMocks()
  })

  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('renders the shared thread action menu as the discoverable card action', () => {
    renderCard(createMockThread())

    expect(screen.getByRole('button', { name: 'Series actions' })).toBeInTheDocument()
    expect(screen.queryByTestId('mobile-dependency-action')).not.toBeInTheDocument()
  })

  it('opens the shared exact-issue actions only when asked, without navigating to Thread', async () => {
    const user = userEvent.setup()
    const onCardClick = vi.fn()
    renderCard(createMockThread(), { onCardClick })
    expect(screen.queryByTestId('queue-issue-sheet')).not.toBeInTheDocument()
    const trigger = screen.getByRole('button', { name: 'Read / Rate / Map issue' })
    expect(trigger).toHaveAttribute('aria-expanded', 'false')
    await user.click(trigger)
    const sheet = screen.getByTestId('queue-issue-sheet')
    expect((await within(sheet).findAllByText('Test Thread')).length).toBeGreaterThan(0)
    expect(onCardClick).not.toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'Read / Rate / Map issue' })).toHaveAttribute('aria-expanded', 'true')
    await user.click(screen.getByRole('button', { name: 'Close modal' }))
    expect(screen.queryByTestId('queue-issue-sheet')).not.toBeInTheDocument()
  })

  it('keeps exact-issue manual actions discoverable on a blocked series', () => {
    renderCard(createMockThread({ is_blocked: true }), { isBlocked: true })
    expect(screen.getByRole('button', { name: 'Read / Rate / Map issue' })).toBeEnabled()
    expect(screen.getByText(/Automatic Roll waits for prerequisites/)).toBeVisible()
  })

  it('opens thread details from the cover and title, but not the card surface', async () => {
    const user = userEvent.setup()
    const onCardClick = vi.fn()
    renderCard(createMockThread(), { onCardClick })

    await user.click(screen.getByTestId('queue-thread-item'))
    expect(onCardClick).not.toHaveBeenCalled()

    const openButtons = screen.getAllByRole('button', { name: 'Open Test Thread' })
    await user.click(openButtons[0])
    await user.click(openButtons[1])

    expect(onCardClick).toHaveBeenCalledTimes(2)
  })

  it('opens thread details from the focused title with Enter or Space', async () => {
    const user = userEvent.setup()
    const onCardClick = vi.fn()
    renderCard(createMockThread(), { onCardClick })

    const title = screen.getAllByRole('button', { name: 'Open Test Thread' }).at(-1)
    expect(title).toBeDefined()
    title?.focus()
    await user.keyboard('{Enter}')
    await user.keyboard(' ')

    expect(onCardClick).toHaveBeenCalledTimes(2)
  })

  it('does not navigate when blocked explanation text or padding is clicked', async () => {
    const user = userEvent.setup()
    const onCardClick = vi.fn()
    renderCard(createMockThread(), { isBlocked: true, onCardClick })

    await user.click(screen.getByTestId('queue-thread-blocked-detail'))

    expect(onCardClick).not.toHaveBeenCalled()
  })

    it('uses the shared action menu for dependency management without opening details', async () => {
      const user = userEvent.setup()
      const onDependencies = vi.fn()
      const onCardClick = vi.fn()
      renderCard(createMockThread(), { onDependencies, onCardClick })

      await openActionMenu(user)
      await user.click(await screen.findByRole('menuitem', { name: 'Manage dependencies' }))

      expect(onDependencies).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
    })

  it('does not treat shared action-menu keyboard activation as card activation', () => {
    const onCardClick = vi.fn()
    renderCard(createMockThread(), { onCardClick })

    const actionMenu = screen.getByRole('button', { name: 'Series actions' })
    fireEvent.keyDown(actionMenu, { key: 'Enter' })
    fireEvent.keyDown(actionMenu, { key: ' ' })

    expect(onCardClick).not.toHaveBeenCalled()
  })

  it('renders blocked thread explanation button when thread is blocked', () => {
    const thread = createMockThread()
    renderCard(thread, {
      isBlocked: true,
      blockingDependencies: [],
    })

    const blockedButton = screen.getByRole('button', { name: /View dependencies for Test Thread/ })
    expect(blockedButton).toBeInTheDocument()
  })

  it('names the blocking dependency and links to the blocker thread', () => {
    const blocker: BlockingDependency = {
      thread_id: 42,
      thread_title: 'Prequel Thread',
      issue_number: '3',
      label: 'Needs Prequel Thread: #3',
    }
    renderCard(createMockThread(), {
      isBlocked: true,
      blockingDependencies: [
        blocker,
        { ...blocker, thread_id: 43, thread_title: 'Other Blocker', label: 'Needs Other Blocker: #1' },
      ],
    })

    const blockerLink = screen.getByRole('link', { name: 'Open Prequel Thread' })
    expect(blockerLink).toHaveAttribute('href', '/thread/42')
    expect(blockerLink).toHaveTextContent('Needs Prequel Thread: #3')
    expect(screen.getByRole('link', { name: 'Open Other Blocker' })).toHaveTextContent('Needs Other Blocker: #1')
  })

  it('does not render blocked explanation when thread is not blocked', () => {
    const thread = createMockThread()
    renderCard(thread)

    expect(screen.queryByRole('button', { name: /View dependencies for/ })).not.toBeInTheDocument()
  })

  it('renders canonical blockers and their editors instead of legacy dependency copy', () => {
    renderCard(createMockThread(), {
      isBlocked: true,
      readingBoundary: {
        thread_id: 1,
        state: 'blocked',
        summary: 'Saga #6 is waiting on 1 live requirement.',
        blockers: [
          {
            kind: 'hold',
            origin: 'reading_list',
            reason: 'Hold in Ultimate: waiting on One Year In #1',
            waiting_on: [
              {
                issue_id: 9,
                thread_id: 2,
                thread_title: 'One Year In',
                issue_number: '1',
                label: 'One Year In #1',
                volume_label: 'One Year In (2025)',
                reading_lists: [],
              },
            ],
            editor: { kind: 'reading_list', list_id: 4, label: 'Ultimate' },
          },
        ],
      },
    })

    expect(screen.getByTestId('canonical-reading-boundary')).toBeInTheDocument()
    expect(screen.getByText('Saga #6 is waiting on 1 live requirement.')).toBeInTheDocument()
    expect(screen.queryByText('Hold in Ultimate: waiting on One Year In #1')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Show all reading requirements' })).toHaveAttribute('aria-expanded', 'false')
    expect(screen.getByRole('link', { name: 'Open One Year In issue #1' })).toHaveAttribute(
      'href',
      '/thread/2?issue=9#issue-9',
    )
    expect(screen.getByRole('link', { name: 'Edit Ultimate' })).toHaveAttribute('href', '/reading-lists/4')
    // The legacy fallback only exists for deployments without canonical data.
    expect(screen.queryByTestId('eligibility-explanation')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: /View dependencies for/ })).not.toBeInTheDocument()
  })

  it('keeps the legacy blocker explanation when canonical boundaries are unavailable', () => {
    renderCard(createMockThread({ blocking_reasons: ['Waiting on Prequel Thread #3'] }), {
      isBlocked: true,
      blockingDependencies: [
        { thread_id: 42, thread_title: 'Prequel Thread', issue_number: '3', label: 'Needs Prequel Thread: #3' },
      ],
      readingBoundary: {
        thread_id: 1,
        state: 'unavailable',
        summary: 'Canonical boundaries are not available for Test Thread.',
        blockers: [],
      },
    })

    expect(screen.queryByTestId('canonical-reading-boundary')).not.toBeInTheDocument()
    expect(screen.getByTestId('eligibility-explanation')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Open Prequel Thread' })).toHaveAttribute('href', '/thread/42')
    expect(screen.getByText('Waiting on Prequel Thread #3')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'View dependencies for Test Thread' })).toBeInTheDocument()
  })

  it('does not show retired history when canonical boundaries are available', () => {
    renderCard(createMockThread(), {
      isBlocked: false,
      readingBoundary: {
        thread_id: 1,
        state: 'available',
        summary: 'Saga #6 is available next.',
        blockers: [],
      },
    })

    expect(screen.queryByTestId('queue-thread-blocked-detail')).not.toBeInTheDocument()
    expect(screen.queryByText('Historical associations — not active blockers')).not.toBeInTheDocument()
    expect(screen.queryByText(/Read & Rate unlocks/i)).not.toBeInTheDocument()
  })

  it('distinguishes blocked Queue cards with continuity styling instead of danger-red', () => {
    const { unmount } = renderCard(createMockThread())
    const unblocked = screen.getByTestId('queue-thread-item')
    expect(unblocked.className).not.toMatch(/bg-red-500/)
    expect(unblocked.className).not.toMatch(/theme-danger/)
    expect(unblocked.className).not.toMatch(/theme-continuity-accent/)
    expect(screen.queryByLabelText('Blocked series')).not.toBeInTheDocument()
    expect(screen.queryByTestId('queue-thread-blocked-detail')).not.toBeInTheDocument()
    unmount()

    renderCard(createMockThread(), {
      isBlocked: true,
      blockingDependencies: [],
    })
    const blocked = screen.getByTestId('queue-thread-item')
    expect(blocked.className).not.toMatch(/bg-red-500/)
    expect(blocked.className).not.toMatch(/theme-danger/)
    expect(screen.getByLabelText('Blocked series')).toHaveClass('text-[var(--theme-continuity-accent)]')

    const detail = screen.getByTestId('queue-thread-blocked-detail')
    expect(detail.className).toMatch(/theme-continuity-accent/)
    expect(detail.className).not.toMatch(/bg-red-500/)
    expect(detail.className).not.toMatch(/text-red-/)
    expect(detail.className).not.toMatch(/theme-danger/)
  })

  it('preserves automatic blocker guidance without disabling direct actions', () => {
    renderCard(createMockThread(), {
      isBlocked: true,
      snoozeDisabled: true,
      snoozeLabel: 'Snooze',
      blockingDependencies: [
        { thread_id: 42, thread_title: 'Prequel Thread', issue_number: '3', label: 'Needs Prequel Thread: #3' },
      ],
    })

    const detail = screen.getByTestId('queue-thread-blocked-detail')
    expect(detail).toHaveTextContent(
      'Automatic Roll waits for prerequisites, but you can still read an exact issue manually.',
    )

    const actionsGroup = screen.getByRole('group', { name: 'Actions for Test Thread' })
    const readButton = within(actionsGroup).getByRole('button', { name: 'Read & Rate' })
    expect(readButton).toBeEnabled()

    expect(screen.getByRole('link', { name: 'Open Prequel Thread' })).toHaveAttribute(
      'href',
      '/thread/42',
    )
  })

  it('includes Snooze in blocked-row guidance when snooze is available', () => {
    renderCard(createMockThread(), {
      isBlocked: true,
      snoozeDisabled: false,
      snoozeLabel: 'Snooze',
      blockingDependencies: [
        { thread_id: 42, thread_title: 'Prequel Thread', issue_number: '3', label: 'Needs Prequel Thread: #3' },
      ],
    })

    const detail = screen.getByTestId('queue-thread-blocked-detail')
    expect(detail).toHaveTextContent(
      'Automatic Roll waits for prerequisites, but you can still read an exact issue manually.',
    )
  })

  it('does not show blocked-row action guidance on unblocked rows', () => {
    renderCard(createMockThread(), {
      isBlocked: false,
      snoozeDisabled: false,
      snoozeLabel: 'Snooze',
    })

    expect(screen.queryByTestId('queue-thread-blocked-detail')).not.toBeInTheDocument()
    expect(screen.queryByText(/Read & Rate unlocks/i)).not.toBeInTheDocument()

    const actionsGroup = screen.getByRole('group', { name: 'Actions for Test Thread' })
    expect(within(actionsGroup).getByRole('button', { name: 'Read & Rate' })).not.toBeDisabled()
  })


  it('keeps manual Read & Rate enabled when the thread is blocked', () => {
    renderCard(createMockThread(), {
      isBlocked: true,
    })

    expect(screen.getByRole('button', { name: 'Read & Rate' })).toBeEnabled()
  })

  it('composes hover with the drag-over tint instead of overriding it on the shared row', () => {
    renderCard(createMockThread(), { isDragOver: true })

    const card = screen.getByTestId('queue-thread-item')
    expect(card.className).toContain('hover:bg-[var(--theme-bg-hover)]')
    expect(card.className).not.toContain('bg-[var(--theme-comic-accent)]/10')

    const tint = screen.getByTestId('queue-thread-drag-over')
    expect(tint).toHaveClass('bg-[var(--theme-comic-accent)]/10')
    expect(tint).toHaveClass('pointer-events-none', 'absolute', 'inset-0')
  })

  it('does not render the drag-over tint when the row is not a drop target', () => {
    renderCard(createMockThread(), { isDragOver: false })

    expect(screen.queryByTestId('queue-thread-drag-over')).not.toBeInTheDocument()
  })

  it('keeps the drag-over tint while a blocked row still carries its continuity cues', () => {
    renderCard(createMockThread(), {
      isDragOver: true,
      isBlocked: true,
      blockingDependencies: [],
    })

    expect(screen.getByTestId('queue-thread-drag-over')).toHaveClass('bg-[var(--theme-comic-accent)]/10')
    expect(screen.getByLabelText('Blocked series')).toHaveClass('text-[var(--theme-continuity-accent)]')
    expect(screen.getByTestId('queue-thread-blocked-detail').className).toMatch(/theme-continuity-accent/)
  })

  it('renders the derived series cover lazily and reveals it after loading', () => {
    renderCard(createMockThread({ title: 'Cover Series', series_cover_image_url: 'https://comicvine.example/covers/series.jpg' }))
    const cover = screen.getByTestId('queue-thread-series-cover')
    const image = within(cover).getByRole('img', { name: 'Cover for Cover Series' })
    expect(image).toHaveAttribute('src', 'https://comicvine.example/covers/series.jpg')
    expect(image).toHaveAttribute('loading', 'lazy')
    expect(image).toHaveClass('opacity-0')

    fireEvent.load(image)
    expect(image).toHaveClass('opacity-100')
    expect(within(cover).queryByRole('status')).not.toBeInTheDocument()
  })

  it('renders a blocked series cover without changing its prerequisite or manual actions', () => {
    const blocker: BlockingDependency = {
      thread_id: 42,
      thread_title: 'Fantastic Four',
      issue_number: '600',
      label: 'Read Fantastic Four #600 first',
    }
    renderCard(createMockThread({ title: 'FF', series_cover_image_url: 'https://comicvine.example/covers/ff.jpg' }), {
      isBlocked: true,
      blockingDependencies: [blocker],
    })
    const image = screen.getByRole('img', { name: 'Cover for FF' })

    fireEvent.load(image)
    expect(image).toHaveClass('opacity-100')
    expect(screen.getByLabelText('Blocked series')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Open Fantastic Four' })).toHaveTextContent('Read Fantastic Four #600 first')
    expect(screen.getByRole('button', { name: 'Read / Rate / Map issue' })).toBeEnabled()
  })

  it('replaces failed series art with No cover while preserving issue actions', () => {
    renderCard(createMockThread({ title: 'Failed Cover', series_cover_image_url: 'https://comicvine.example/covers/missing.jpg' }))

    fireEvent.error(screen.getByRole('img', { name: 'Cover for Failed Cover' }))
    expect(screen.getByTestId('queue-thread-series-cover-placeholder')).toHaveAttribute('aria-label', 'No cover for Failed Cover')
    expect(screen.queryByRole('img', { name: 'Cover for Failed Cover' })).not.toBeInTheDocument()
    expect(screen.queryByRole('status')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Read / Rate / Map issue' })).toBeEnabled()
  })

  it('does not carry visible art into a replacement cover for the same thread', () => {
    const thread = createMockThread({ title: 'Changing Cover', series_cover_image_url: 'https://comicvine.example/covers/first.jpg' })
    const { props, rerender } = renderCard(thread)
    const first = screen.getByRole('img', { name: 'Cover for Changing Cover' })
    fireEvent.load(first)
    expect(first).toHaveClass('opacity-100')

    rerender(
      <MemoryRouter>
        <ToastProvider>
          <PositionMenuProvider>
            <QueueThreadCard
              {...props}
              thread={{ ...thread, series_cover_image_url: 'https://comicvine.example/covers/second.jpg' }}
            />
          </PositionMenuProvider>
        </ToastProvider>
      </MemoryRouter>,
    )
    const second = screen.getByRole('img', { name: 'Cover for Changing Cover' })
    expect(second).not.toBe(first)
    expect(second).toHaveClass('opacity-0')

    fireEvent.error(first)
    expect(second).toHaveClass('opacity-0')
    expect(screen.queryByTestId('queue-thread-series-cover-placeholder')).not.toBeInTheDocument()
    fireEvent.load(second)
    expect(second).toHaveClass('opacity-100')
  })

  it('resets cover state when a far-down virtualized row is recycled for a blocked series', () => {
    const firstThread = createMockThread({
      id: 29,
      title: 'Black Panther',
      queue_position: 29,
      series_cover_image_url: 'https://comicvine.example/covers/black-panther.jpg',
    })
    const blocker: BlockingDependency = {
      thread_id: 42,
      thread_title: 'Fantastic Four',
      issue_number: '600',
      label: 'Read Fantastic Four #600 first',
    }
    const { props, rerender } = renderCard(firstThread, { index: 28 })
    const first = screen.getByRole('img', { name: 'Cover for Black Panther' })
    fireEvent.load(first)
    expect(first).toHaveClass('opacity-100')

    rerender(
      <MemoryRouter>
        <ToastProvider>
          <PositionMenuProvider>
            <QueueThreadCard
              {...props}
              index={34}
              isBlocked
              blockingDependencies={[blocker]}
              thread={createMockThread({
                id: 35,
                title: 'FF',
                queue_position: 35,
                series_cover_image_url: 'https://comicvine.example/covers/ff.jpg',
              })}
            />
          </PositionMenuProvider>
        </ToastProvider>
      </MemoryRouter>,
    )
    const replacement = screen.getByRole('img', { name: 'Cover for FF' })
    expect(replacement).not.toBe(first)
    expect(replacement).toHaveAttribute('src', 'https://comicvine.example/covers/ff.jpg')
    expect(replacement).toHaveClass('opacity-0')
    expect(screen.getByText('#35')).toBeInTheDocument()

    fireEvent.error(first)
    expect(replacement).toHaveClass('opacity-0')
    expect(screen.queryByTestId('queue-thread-series-cover-placeholder')).not.toBeInTheDocument()
    fireEvent.load(replacement)
    expect(replacement).toHaveClass('opacity-100')
    expect(screen.getByLabelText('Blocked series')).toBeInTheDocument()
    expect(screen.getByRole('link', { name: 'Open Fantastic Four' })).toHaveTextContent(
      'Read Fantastic Four #600 first',
    )
  })

  it('shows the existing No cover placeholder when no confirmed series cover exists', () => {
    renderCard(createMockThread({ title: 'Bare Series', series_cover_image_url: null }))
    const placeholder = screen.getByTestId('queue-thread-series-cover-placeholder')
    expect(placeholder).toHaveAttribute('aria-label', 'No cover for Bare Series')
    expect(screen.queryByRole('img', { name: /Cover for Bare Series/ })).not.toBeInTheDocument()
  })

  it('settles a cached cover immediately when the Queue row is revisited after navigation', () => {
    // Browser cache hits do not always replay a load event on a freshly
    // mounted <img>. Navigating away and back must not leave the row stuck on
    // a spinner or a transparent image (issue #5692).
    vi.spyOn(HTMLImageElement.prototype, 'complete', 'get').mockReturnValue(true)
    vi.spyOn(HTMLImageElement.prototype, 'naturalWidth', 'get').mockReturnValue(240)
    vi.spyOn(HTMLImageElement.prototype, 'naturalHeight', 'get').mockReturnValue(360)
    const url = 'https://comicvine.example/covers/revisited.jpg'
    const thread = createMockThread({ title: 'Revisited Series', series_cover_image_url: url })

    const first = renderCard(thread)
    const firstCover = first.getByTestId('queue-thread-series-cover')
    expect(within(firstCover).getByRole('img')).toHaveClass('opacity-100')
    expect(within(firstCover).queryByRole('status')).not.toBeInTheDocument()
    first.unmount()

    const revisited = renderCard(thread)
    const cover = revisited.getByTestId('queue-thread-series-cover')
    const image = within(cover).getByRole('img', { name: 'Cover for Revisited Series' })
    expect(image).not.toBe(firstCover.querySelector('img'))
    expect(image).toHaveAttribute('src', url)
    expect(image).toHaveClass('opacity-100')
    expect(within(cover).queryByRole('status')).not.toBeInTheDocument()
  })

  it('renders thread title', () => {
    const thread = createMockThread({ title: 'Amazing Spider-Man' })
    renderCard(thread)
    expect(screen.getAllByText('Amazing Spider-Man').length).toBeGreaterThan(0)
  })

  it('keeps the title button from collapsing in the cover-first tile', () => {
    const thread = createMockThread({ title: 'Very Long Thread Title That Would Previously Collapse' })
    const { unmount } = renderCard(thread)

    const titleButton = screen.getByRole('button', { name: `Open ${thread.title}` })
    expect(titleButton).toHaveClass('min-w-24', 'flex-1')

    // The card is a cover-first vertical tile at every width. It must not switch
    // to the retired horizontal row from the list container's @2xl width (#2284).
    const card = screen.getByTestId('queue-thread-item')
    expect(card).toHaveClass('flex-col')
    expect(card).not.toHaveClass('md:flex-row')
    expect(card).not.toHaveClass('@2xl:flex-row')

    unmount()
  })

  it('does not render the retired thread format label', () => {
    // The stored column is inert; even a legacy response carrying a value must
    // not surface it in the queue card (#6089).
    const thread: ThreadListItem & { format: string } = {
      ...createMockThread({}),
      format: 'Trade Paperback',
    }
    renderCard(thread)
    expect(screen.queryByText('Trade Paperback')).not.toBeInTheDocument()
  })

  it('renders series metadata for a fully mapped series with year, volume, and publisher', () => {
    const thread = createMockThread({
      title: 'Uncanny X-Men',
      series_metadata: {
        year: 2013,
        volume: 'Vol. 3',
        publisher: 'Marvel',
      },
    })
    renderCard(thread)

    const metadata = screen.getByTestId('queue-series-metadata')
    expect(within(metadata).getByText('Series metadata:')).toBeInTheDocument()
    expect(screen.getByText('2013')).toBeInTheDocument()
    expect(screen.getByText('Vol. 3')).toBeInTheDocument()
    expect(screen.getByText('Marvel')).toBeInTheDocument()
  })

  it('renders a truthful "Volume unknown" fallback for a partially mapped series', () => {
    const thread = createMockThread({
      title: 'Some Series',
      series_metadata: {
        year: 2020,
        volume: null,
        publisher: 'DC Comics',
      },
    })
    renderCard(thread)

    expect(screen.getByText('2020')).toBeInTheDocument()
    expect(screen.getByText('Volume unknown')).toBeInTheDocument()
    expect(screen.getByText('DC Comics')).toBeInTheDocument()
    expect(screen.queryByText('Vol.')).not.toBeInTheDocument()
  })

  it('renders a truthful "Year unknown" fallback for a mapped series without a confirmed year', () => {
    const thread = createMockThread({
      title: 'Some Series',
      series_metadata: {
        year: null,
        volume: 'Vol. 1',
        publisher: null,
      },
    })
    renderCard(thread)

    expect(screen.getByText('Year unknown')).toBeInTheDocument()
    expect(screen.getByText('Vol. 1')).toBeInTheDocument()
    expect(screen.queryByText('2020')).not.toBeInTheDocument()
    expect(screen.queryByText('DC Comics')).not.toBeInTheDocument()
  })

  it('renders "Unmapped series" fallback when series_metadata is null', () => {
    const thread = createMockThread({
      title: 'Unknown Series',
      series_metadata: null,
    })
    renderCard(thread)

    expect(screen.getByTestId('series-unmapped')).toHaveTextContent('Unmapped series')
  })

  it('renders "No confirmed metadata" when series_metadata exists but all fields are null', () => {
    const thread = createMockThread({
      title: 'Mapped But No Metadata',
      series_metadata: {
        year: null,
        volume: null,
        publisher: null,
      },
    })
    renderCard(thread)

    expect(screen.getByText('No confirmed metadata')).toBeInTheDocument()
  })

  it('renders singular "1 issue remaining" for a single remaining issue', () => {
    const thread = createMockThread({ issues_remaining: 1 })
    renderCard(thread)
    expect(screen.getByText('1 issue remaining')).toBeInTheDocument()
  })

  it('renders issues remaining count', () => {
    const thread = createMockThread({ issues_remaining: 7 })
    renderCard(thread)
    expect(screen.getByText('7 issues remaining')).toBeInTheDocument()
  })

  it('does not label unblocked queue rows as Next or Queued', () => {
    const { unmount } = renderCard(createMockThread({ queue_position: 1 }))
    expect(screen.queryByText(/^Next$/)).not.toBeInTheDocument()
    expect(screen.queryByText(/^Queued$/)).not.toBeInTheDocument()
    expect(screen.getByText('#1')).toBeInTheDocument()
    unmount()

    renderCard(createMockThread({ id: 2, title: 'Second Thread', queue_position: 2 }))
    expect(screen.queryByText(/^Next$/)).not.toBeInTheDocument()
    expect(screen.queryByText(/^Queued$/)).not.toBeInTheDocument()
    expect(screen.getByText('#2')).toBeInTheDocument()
  })

  it('labels only blocked rows', () => {
    const { unmount } = renderCard(createMockThread())
    expect(screen.queryByText('Blocked')).not.toBeInTheDocument()
    unmount()

    renderCard(createMockThread(), { isBlocked: true })
    expect(screen.getByText('Blocked')).toBeInTheDocument()
  })

  it('renders the remaining issue count without next wording', () => {
    const thread = createMockThread({
      total_issues: 10,
      issues_remaining: 3,
      next_unread_issue_number: '5',
    })
    renderCard(thread)
    expect(screen.getByText('3 issues remaining')).toBeInTheDocument()
    expect(screen.queryByText(/Up next/)).not.toBeInTheDocument()
    expect(screen.queryByText(/^Next$/)).not.toBeInTheDocument()
  })

  it('renders notes when present', () => {
    const thread = createMockThread({ notes: 'This is a note' })
    renderCard(thread)
    expect(screen.getByText('This is a note')).toBeInTheDocument()
  })

  it('wrap-breaks long imported URLs in notes so they cannot bleed across cards', () => {
    const thread = createMockThread({
      notes:
        'Imported: https://www.leagueofcomicgeeks.com/issue/14276/annihilation-protocol-the-gathering-storm-annual-special-edition-collectors-variant',
    })
    renderCard(thread)

    const notes = screen.getByText(/Imported: https:\/\/www\.leagueofcomicgeeks\.com/)
    expect(notes).toHaveClass('[overflow-wrap:anywhere]', 'break-words')
  })

  it('exposes the full thread title via native tooltip on the title button', () => {
    const thread = createMockThread({ title: 'Free Comic Book Day 2025: Amazing Spider-Man' })
    renderCard(thread)

    expect(screen.getByRole('button', { name: `Open ${thread.title}` })).toHaveAttribute(
      'title',
      thread.title,
    )
  })

  it('shows only exact canonical list references, never the retired crossover', () => {
    renderCard(createMockThread({ id: 3186, title: 'Ultimate Black Panther' }), {
      readingListReferences: [{ listId: 1000008, name: 'Ultimate Universe' }],
    })
    expect(screen.getByRole('link', { name: 'Ultimate Universe' })).toHaveAttribute('href', '/reading-lists/1000008')
    expect(screen.queryByRole('link', { name: 'Ultimate Universe Reading Order' })).not.toBeInTheDocument()
    expect(screen.queryByText('Loading crossovers…')).not.toBeInTheDocument()
    expect(screen.queryByText('Crossovers unavailable')).not.toBeInTheDocument()
  })

  it('renders separate same-named canonical lists by immutable identity', () => {
    renderCard(createMockThread(), {
      readingListReferences: [
        { listId: 11, name: 'Shared title' },
        { listId: 12, name: 'Shared title' },
      ],
    })
    expect(screen.getAllByRole('link', { name: 'Shared title' }).map(link => link.getAttribute('href')))
      .toEqual(['/reading-lists/11', '/reading-lists/12'])
  })

  it('shows the true queue position and hides the drag handle outside Position sort (MQA-QUEUE-006)', () => {
    const positionCard = renderCard(createMockThread({ queue_position: 22 }), { sortBy: 'position' })

    expect(screen.getByText('#22')).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Drag to reorder' })).toBeInTheDocument()

    positionCard.unmount()

    // The drag handle disappears because dragging only reorders position
    // order, but the reader keeps the true saved position label.
    renderCard(createMockThread({ queue_position: 22 }), { sortBy: 'alphabetical' })

    expect(screen.queryByRole('button', { name: 'Drag to reorder' })).not.toBeInTheDocument()
    expect(screen.getByText('#22')).toBeInTheDocument()
  })

  it('handles keyboard, drag, blocked dependency, and all position-menu callbacks', async () => {
    const user = userEvent.setup()
    // SAFETY: every callback name is paired with a vi.fn of the same arity
    const callbacks = Object.fromEntries([
      'onCardClick', 'onDragStart', 'onDragEnd', 'onDragOver', 'onDrop', 'onDependencies',
      'onMoveToFront', 'onMoveToBack', 'onReposition', 'onEdit',
    ].map((name) => [name, vi.fn()])) as Record<string, ReturnType<typeof vi.fn>>
    renderCard(createMockThread({ total_issues: null, issues_remaining: 0, notes: null }), {
      isBlocked: true,
      blockingDependencies: [],
      isDragOver: true,
      ...callbacks,
    })
    const dependencyButton = screen.getByRole('button', { name: /view dependencies/i })
    await user.click(dependencyButton)
    expect(callbacks.onDependencies).toHaveBeenCalled()

    const openButton = screen.getByRole('button', { name: 'Open Test Thread' })
    openButton.focus()
    await user.keyboard('{Enter}')
    await user.keyboard(' ')
    expect(callbacks.onCardClick).toHaveBeenCalledTimes(2)

    const threadCard = screen.getByTestId('queue-thread-item')
    const drag = screen.getByRole('button', { name: 'Drag to reorder' })
    await user.click(drag)
    fireEvent.dragStart(drag)
    fireEvent.dragEnd(drag)
    fireEvent.dragOver(threadCard)
    fireEvent.drop(threadCard)
    expect(callbacks.onDragStart).toHaveBeenCalled()
    expect(callbacks.onDragEnd).toHaveBeenCalled()
    expect(callbacks.onDragOver).toHaveBeenCalled()
    expect(callbacks.onDrop).toHaveBeenCalled()
    await openActionMenu(user)
    await user.click(await screen.findByRole('menuitem', { name: 'Manage dependencies' }))
    expect(callbacks.onDependencies).toHaveBeenCalledTimes(2)
    })
    
    it('exercises PositionMenu descendants and confirms onCardClick is not invoked', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      const onDependencies = vi.fn()
      const onMoveToFront = vi.fn()
      const onMoveToBack = vi.fn()
      const onEdit = vi.fn()
      
      renderCard(createMockThread(), { onCardClick, onDependencies, onMoveToFront, onMoveToBack, onEdit })

      // Test Move to Front via the real overflow menu
      await openActionMenu(user)
      await user.click(await screen.findByRole('menuitem', { name: 'Move to front' }))
      expect(onMoveToFront).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
      
      // Reset mocks
      vi.clearAllMocks()
      
      // Test Move to Back
      await openActionMenu(user)
      await user.click(await screen.findByRole('menuitem', { name: 'Move to back' }))
      expect(onMoveToBack).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
      
      // Reset mocks
      vi.clearAllMocks()
      
      // Test Edit
      await openActionMenu(user)
      await user.click(await screen.findByRole('menuitem', { name: 'Edit series' }))
      expect(onEdit).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
      
      // Reset mocks
      vi.clearAllMocks()
      
      // Test Dependencies
      await openActionMenu(user)
      await user.click(await screen.findByRole('menuitem', { name: 'Manage dependencies' }))
      expect(onDependencies).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
    })
    
    it('exercises QueueThreadActions descendants and confirms onCardClick is not invoked', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      renderCard(createMockThread(), {
        onCardClick,
        snoozeLabel: 'Snooze',
      })

      const actionsContainer = screen.getByRole('group', { name: /Actions for Test Thread/i })

      const readButton = actionsContainer.querySelector('button[aria-label="Read & Rate"]')

      // SAFETY: the queried node is the element the component rendered under test
      await user.click(readButton as HTMLElement)
      expect(screen.getByTestId('queue-issue-sheet')).toBeInTheDocument()
      expect(onCardClick).not.toHaveBeenCalled()
    })

    it('exercises PositionMenu descendants (Edit, Snooze) and confirms onCardClick is not invoked', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      const onEdit = vi.fn()
      const onSnooze = vi.fn()

      renderCard(createMockThread(), {
        onCardClick,
        onEdit,
        onSnooze,
        snoozeLabel: 'Snooze',
      })

      await openActionMenu(user)
      await user.click(await screen.findByRole('menuitem', { name: 'Edit series' }))
      expect(onEdit).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()

      vi.clearAllMocks()

      await openActionMenu(user)
      await user.click(await screen.findByRole('menuitem', { name: 'Snooze' }))
      expect(onSnooze).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
    })
    
    it('opens an exact Reading List without triggering the parent card', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      renderCard(createMockThread(), {
        onCardClick,
        readingListReferences: [{ listId: 1000008, name: 'Ultimate Universe' }],
      })
      const link = screen.getByRole('link', { name: 'Ultimate Universe' })
      expect(link).toHaveAttribute('href', '/reading-lists/1000008')
      await user.click(link)
      expect(onCardClick).not.toHaveBeenCalled()
    })
    
    it('exercises drag handle and confirms onCardClick is not invoked', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      const onDragStart = vi.fn()
      const onDragEnd = vi.fn()
      const onDragOver = vi.fn()
      const onDrop = vi.fn()
      
      renderCard(createMockThread(), { 
        onCardClick, 
        onDragStart, 
        onDragEnd, 
        onDragOver, 
        onDrop 
      })

      // Test drag handle
      const dragHandle = screen.getByRole('button', { name: /Drag to reorder/i })
      
      await user.click(dragHandle)
      expect(onCardClick).not.toHaveBeenCalled()
      
      // Simulate drag events
      fireEvent.dragStart(dragHandle)
      expect(onDragStart).toHaveBeenCalledTimes(1)
      fireEvent.dragEnd(dragHandle)
      
      const threadCard = screen.getByTestId('queue-thread-item')
      fireEvent.dragOver(threadCard)
      fireEvent.drop(threadCard)
      
      expect(onDragOver).toHaveBeenCalledTimes(1)
      expect(onDrop).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
    })
    
    it('exercises blocked dependency button and confirms onCardClick is not invoked', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      const onDependencies = vi.fn()
      
      renderCard(createMockThread({ 
        id: 1, 
        title: 'Blocked Test Thread' 
      }), { 
        onCardClick, 
        onDependencies,
        isBlocked: true,
        blockingDependencies: []
      })

      // Test blocked dependency button
      const blockedButton = screen.getByRole('button', { name: /View dependencies for Blocked Test Thread/ })
      
      await user.click(blockedButton)
      expect(onDependencies).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
    })

    it('renders snooze button in PositionMenu with aria-disabled when not the pending thread', async () => {
      const user = userEvent.setup()
      renderCard(createMockThread(), {
        snoozeDisabled: true,
        snoozeLabel: 'Snooze',
      })

      await openActionMenu(user)
      const snoozeButton = await screen.findByRole('menuitem', { name: 'Snooze' })
      expect(snoozeButton).toBeDisabled()
    })

    it('renders snooze button in PositionMenu without aria-disabled when enabled', async () => {
      const user = userEvent.setup()
      renderCard(createMockThread(), {
        snoozeDisabled: false,
        snoozeLabel: 'Snooze',
      })

      await openActionMenu(user)
      const snoozeButton = await screen.findByRole('menuitem', { name: 'Snooze' })
      expect(snoozeButton).not.toBeDisabled()
    })

    it('opens the Map series repair dialog from an unresolved mapping indicator', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      const threadWithMapping: ThreadListItem = {
        ...createMockThread(),
        comicvine_mapping: {
          status: 'unresolved',
          tracked_issue_count: 4,
          metadata_missing_count: 0,
          confirmed_issue_count: 0,
          needs_mapping_count: 4,
          needs_review_count: 0,
        },
      }
      renderCard(threadWithMapping, { onCardClick })

      expect(screen.getByText('4 issues need mapping')).toBeInTheDocument()
      expect(screen.queryByTestId('queue-map-series-dialog')).not.toBeInTheDocument()

      await user.click(screen.getByTestId('queue-map-series-btn'))

      const dialog = screen.getByTestId('queue-map-series-dialog')
      expect(dialog).toBeInTheDocument()
      expect(within(dialog).getByLabelText('Search ComicVine volumes')).toHaveValue('Test Thread')
      expect(onCardClick).not.toHaveBeenCalled()

      await user.click(await within(dialog).findByRole('button', { name: /Stormwatch/ }))
      await user.click(await within(dialog).findByTestId('queue-map-series-approve'))
      await user.click(await within(dialog).findByTestId('queue-map-series-dismiss'))

      expect(screen.queryByTestId('queue-map-series-dialog')).not.toBeInTheDocument()
    })

    it('stays quiet without a Map series action for fully mapped series', () => {
      const threadWithMapping: ThreadListItem = {
        ...createMockThread(),
        comicvine_mapping: {
          status: 'fully_mapped',
          tracked_issue_count: 5,
          metadata_missing_count: 0,
          confirmed_issue_count: 5,
          needs_mapping_count: 0,
          needs_review_count: 0,
        },
      }
      renderCard(threadWithMapping)

      expect(screen.queryByTestId('queue-map-series-btn')).not.toBeInTheDocument()
      expect(screen.queryByTestId('queue-map-series-dialog')).not.toBeInTheDocument()
    })

  it('renders the thread tags on the Queue row so tags are scannable before rolling (#3425)', () => {
    const thread = createMockThread({
      title: 'Spider-Man',
      tags: [
        {
          id: 4,
          name: 'Physical',
          normalized_name: 'physical',
          scope: 'global',
          owner_user_id: null,
          color: '#3B82F6',
          created_at: '2024-01-01T00:00:00.000Z',
          updated_at: '2024-01-01T00:00:00.000Z',
        },
      ],
    })
    renderCard(thread)

    const group = screen.getByRole('region', { name: 'Tags for Spider-Man' })
    expect(within(group).getByText('Physical')).toBeInTheDocument()
  })

  it('renders no tag group on an untagged Queue row', () => {
    renderCard(createMockThread({ title: 'Untagged Saga' }))

    expect(
      screen.queryByRole('region', { name: 'Tags for Untagged Saga' }),
    ).not.toBeInTheDocument()
  })

    it('distinguishes review-needed indicator from an ordinary unmapped pill', () => {
      const threadWithMapping: ThreadListItem = {
        ...createMockThread(),
        comicvine_mapping: {
          status: 'needs_review',
          tracked_issue_count: 3,
          metadata_missing_count: 0,
          confirmed_issue_count: 1,
          needs_mapping_count: 0,
          needs_review_count: 2,
        },
      }
      renderCard(threadWithMapping)

      expect(screen.getByText('2 issues need review')).toBeInTheDocument()
      expect(screen.queryByText(/need mapping/)).toBeNull()
      expect(screen.getByTestId('queue-map-series-btn')).toBeInTheDocument()
    })
  })
describe('series Stop reading (#6746)', () => {
  it('opens the one shared confirmation from the Queue series card', async () => {
    const user = userEvent.setup()
    renderCard(createMockThread({ id: 42, title: 'Ultimate Black Panther' }))

    await user.click(screen.getByRole('button', { name: 'Stop reading Ultimate Black Panther' }))

    expect(screen.getByRole('dialog', { name: 'Stop reading this series' })).toBeInTheDocument()
  })
})
