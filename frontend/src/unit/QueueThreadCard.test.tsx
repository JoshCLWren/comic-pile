import { fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import QueueThreadCard from '../pages/QueuePage/QueueThreadCard'
import type { BlockingDependency, ThreadListItem } from '../types'
import type { components } from '../generated/openapi'
type ComicVineMappingHealth = components['schemas']['ComicVineMappingHealth']

vi.mock('../components/Tooltip', () => ({
  default: ({ children, content }: { children: React.ReactNode; content?: string }) => (
    <div data-testid="mock-tooltip" data-content={content}>{children}</div>
  ),
}))

vi.mock('../pages/QueuePage/QueueNextIssueCard', () => ({
  default: ({ threadId }: { threadId: number }) => (
    <div data-testid="mock-queue-next-issue">Canonical issue lookup for {threadId}</div>
  ),
}))

vi.mock('../components/ComicIssueMappingAction', () => ({
  default: ({ issueId, issueNumber }: { issueId: number; issueNumber: string }) => (
    <button type="button" data-testid={`mock-map-issue-${issueId}`}>
      Map #{issueNumber}
    </button>
  ),
}))

vi.mock('../services/api-comicvine', () => ({
  comicVineApi: {
    refreshMetadata: vi.fn().mockResolvedValue({ outcome: 'complete' }),
  },
}))

vi.mock('../components/MarqueeTitle', () => ({
  MarqueeTitle: ({ title }: { title: string }) => <span data-testid="mock-marquee">{title}</span>,
}))

vi.mock('../components/PositionMenu', () => ({
  default: ({
    onDependencies,
    onMoveToFront,
    onMoveToBack,
    onEdit,
    onDelete,
    onSnooze,
    snoozeLabel,
    snoozeDisabled,
  }: {
    onDependencies: () => void
    onMoveToFront: () => void
    onMoveToBack: () => void
    onEdit: () => void
    onDelete: () => void
    onSnooze?: (thread: ThreadListItem) => void
    snoozeLabel?: string
    snoozeDisabled?: boolean
  }) => (
    <div data-testid="mock-position-menu">
      <button type="button" data-testid="mock-position-move-to-front" onClick={onMoveToFront}>
        Move to Front
      </button>
      <button type="button" data-testid="mock-position-move-to-back" onClick={onMoveToBack}>
        Move to Back
      </button>
      <button type="button" data-testid="mock-position-edit" onClick={onEdit}>
        Edit
      </button>
      {snoozeLabel && (
        <button
          type="button"
          data-testid="mock-position-snooze"
          // SAFETY: the card forwards the thread to onSnooze without reading its fields
          onClick={onSnooze ? () => onSnooze({} as ThreadListItem) : undefined}
          disabled={snoozeDisabled}
        >
          {snoozeLabel}
        </button>
      )}
      <button type="button" data-testid="mock-position-dependencies" onClick={onDependencies}>
        Dependencies
      </button>
      <button type="button" data-testid="mock-position-delete" onClick={onDelete}>
        Delete
      </button>
    </div>
  ),
}))

vi.mock('../components/QueueMapSeriesDialog', () => ({
  default: ({
    isOpen,
    threadTitle,
    onClose,
    onMapped,
  }: {
    isOpen: boolean
    threadTitle: string
    onClose: () => void
    onMapped: (ids: number[]) => void
  }) =>
    isOpen ? (
      <div data-testid="mock-map-series-dialog">
        <span data-testid="mock-map-series-thread">{threadTitle}</span>
        <button type="button" data-testid="mock-map-series-close" onClick={onClose}>
          Close
        </button>
        <button type="button" data-testid="mock-map-series-done" onClick={() => onMapped([7])}>
          Done
        </button>
      </div>
    ) : null,
}))

function createMockThread(overrides: Partial<ThreadListItem> = {}): ThreadListItem {
  return {
    id: 1,
    title: 'Test Thread',
    issues_remaining: 5,
    total_issues: 10,
    next_unread_issue_number: null,
    queue_position: 1,
    status: 'active',
    is_blocked: false,
    blocking_reasons: [],
    notes: null,
    last_activity_at: null,
    created_at: '2024-01-01T00:00:00.000Z',
    comicvine_mapping: null,
    ...overrides,
  }
}

function renderCard(thread: ThreadListItem, overrides: Partial<Parameters<typeof QueueThreadCard>[0]> = {}) {
  const defaults = {
    thread,
    index: 0,
    isBlocked: false,
    // SAFETY: this fixture declares no blocking dependencies
    blockingDependencies: [] as BlockingDependency[],
    // SAFETY: empty literal satisfies the DependencyGroupSummary subset this card renders.
    crossoverGroups: [] as { id: number; name: string }[],
    crossoverGroupsLoading: false,
    crossoverGroupsError: false,
    isDragOver: false,
    snoozeIcon: '',
    snoozeLabel: '',
    snoozeDisabled: false,
    onCardClick: vi.fn(),
    onDragStart: vi.fn(),
    onDragEnd: vi.fn(),
    onDragOver: vi.fn(),
    onDrop: vi.fn(),
    onSnooze: vi.fn(),
    onMoveToFront: vi.fn(),
    onMoveToBack: vi.fn(),
    onReposition: vi.fn(),
    onEdit: vi.fn(),
    onDependencies: vi.fn(),
    onDelete: vi.fn(),
    ...overrides,
  }
  return {
    props: defaults,
    ...render(
      <MemoryRouter>
        <QueueThreadCard {...defaults} />
      </MemoryRouter>,
    ),
  }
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

    expect(screen.getAllByTestId('mock-position-menu')).toHaveLength(1)
    expect(screen.queryByTestId('mobile-dependency-action')).not.toBeInTheDocument()
  })

  it('opens the shared exact-issue actions only when asked, without navigating to Thread', async () => {
    const user = userEvent.setup()
    const onCardClick = vi.fn()
    renderCard(createMockThread(), { onCardClick })
    expect(screen.queryByTestId('mock-queue-next-issue')).not.toBeInTheDocument()
    const trigger = screen.getByRole('button', { name: 'Read / Rate / Map issue' })
    expect(trigger).toHaveAttribute('aria-expanded', 'false')
    await user.click(trigger)
    expect(screen.getByTestId('mock-queue-next-issue')).toHaveTextContent('Canonical issue lookup for 1')
    expect(onCardClick).not.toHaveBeenCalled()
    expect(screen.getByRole('button', { name: 'Hide issue actions' })).toHaveAttribute('aria-expanded', 'true')
    await user.click(screen.getByRole('button', { name: 'Hide issue actions' }))
    expect(screen.queryByTestId('mock-queue-next-issue')).not.toBeInTheDocument()
  })

  it('shows the truthful maintenance count and direct rows without opening Thread', async () => {
    const user = userEvent.setup()
    const onCardClick = vi.fn()
    const thread = createMockThread({
      title: 'Stormwatch Vol. 1',
      maintenance: {
        unmapped_issue_count: 1,
        mapped_missing_cover_count: 1,
        missing_cover_issue_count: 2,
        affected_issue_count: 2,
        affected_issues: [
          {
            issue_id: 41,
            issue_number: '3',
            status: 'read',
            has_confirmed_identity: false,
            cover_image_url: null,
          },
          {
            issue_id: 42,
            issue_number: '4',
            status: 'unread',
            has_confirmed_identity: true,
            cover_image_url: null,
          },
        ],
        affected_issue_limit_reached: false,
      },
    })
    renderCard(thread, { onCardClick })

    const toggle = screen.getByRole('button', { name: 'Show 2 matching comics' })
    expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await user.click(toggle)

    expect(onCardClick).not.toHaveBeenCalled()
    expect(screen.getByTestId('queue-maintenance-issues')).toHaveTextContent(
      '2 matching issues',
    )
    expect(screen.getByText('Mapped, but no usable cover is stored')).toBeInTheDocument()
    expect(screen.getByText('Not mapped to ComicVine yet')).toBeInTheDocument()
    expect(screen.getByTestId('mock-map-issue-41')).toHaveTextContent('Map #3')
    expect(screen.getByRole('button', { name: 'Retry cover' })).toBeInTheDocument()
  })

  it('keeps exact-issue manual actions discoverable on a blocked series', () => {
    renderCard(createMockThread({ is_blocked: true }), { isBlocked: true })
    expect(screen.getByRole('button', { name: 'Read / Rate / Map issue' })).toBeEnabled()
    expect(screen.getByText(/Automatic Roll waits for prerequisites/)).toBeVisible()
  })

  it('opens thread details when the card surface is clicked', async () => {
    const user = userEvent.setup()
    const onCardClick = vi.fn()
    renderCard(createMockThread(), { onCardClick })

    await user.click(screen.getByTestId('queue-thread-item'))

    expect(onCardClick).toHaveBeenCalledTimes(1)
  })

  it('opens thread details from the focused card with Enter or Space', async () => {
    const user = userEvent.setup()
    const onCardClick = vi.fn()
    renderCard(createMockThread(), { onCardClick })

    const card = screen.getByRole('link', { name: 'Open Test Thread details' })
    card.focus()
    await user.keyboard('{Enter}')
    await user.keyboard(' ')

    expect(onCardClick).toHaveBeenCalledTimes(2)
  })

    it('uses the shared action menu for dependency management without opening details', async () => {
      const user = userEvent.setup()
      const onDependencies = vi.fn()
      const onCardClick = vi.fn()
      renderCard(createMockThread(), { onDependencies, onCardClick })

      await user.click(screen.getByTestId('mock-position-dependencies'))

      expect(onDependencies).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
    })

  it('does not treat shared action-menu keyboard activation as card activation', () => {
    const onCardClick = vi.fn()
    renderCard(createMockThread(), { onCardClick })

    const actionMenu = screen.getByTestId('mock-position-menu')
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
      snoozeIcon: '😴',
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
      snoozeIcon: '😴',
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
      snoozeIcon: '😴',
    })

    expect(screen.queryByTestId('queue-thread-blocked-detail')).not.toBeInTheDocument()
    expect(screen.queryByText(/Read & Rate unlocks/i)).not.toBeInTheDocument()

    const actionsGroup = screen.getByRole('group', { name: 'Actions for Test Thread' })
    expect(within(actionsGroup).getByRole('button', { name: 'Read & Rate' })).not.toBeDisabled()
  })

  it('keeps crossover load errors out of dependency continuity styling', () => {
    renderCard(createMockThread(), {
      crossoverGroups: [],
      crossoverGroupsError: true,
    })

    expect(screen.getByText('Crossovers unavailable')).toHaveClass('text-[var(--theme-error)]/80')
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
        <QueueThreadCard
          {...props}
          thread={{ ...thread, series_cover_image_url: 'https://comicvine.example/covers/second.jpg' }}
        />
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
    expect(screen.getByTestId('mock-marquee')).toHaveTextContent('Amazing Spider-Man')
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

  it('hides "Up next" for blocked threads even when a next unread issue exists', () => {
    const thread = createMockThread({
      total_issues: 10,
      issues_remaining: 3,
      next_unread_issue_number: '5',
      is_blocked: true,
    })
    renderCard(thread, { isBlocked: true, blockingDependencies: [{ thread_id: 2, thread_title: 'Prerequisite', issue_number: '4', label: 'Blocked by a prerequisite' }] })
    expect(screen.queryByText(/Up next/)).not.toBeInTheDocument()
    expect(screen.getByText('3 issues remaining')).toBeInTheDocument()
  })

  it('renders singular "1 issue remaining" in the "Up next" line when only one issue remains', () => {
    const thread = createMockThread({
      total_issues: 10,
      issues_remaining: 1,
      next_unread_issue_number: '5',
    })
    renderCard(thread)
    expect(screen.getByText('Up next: #5 · 1 issue remaining')).toBeInTheDocument()
  })

  it('renders next unread issue number when migrated and available', () => {
    const thread = createMockThread({
      issues_remaining: 3,
      next_unread_issue_number: '5',
    })
    renderCard(thread)
    expect(screen.getByText('Up next: #5 · 3 issues remaining')).toBeInTheDocument()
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

  it('renders multiple crossover memberships supplied by the Queue batch loader', () => {
    renderCard(createMockThread(), {
      crossoverGroups: [
        { id: 11, name: 'Rotworld' },
        { id: 12, name: 'Night of the Owls' },
      ],
    })

    expect(screen.getByRole('link', { name: 'Rotworld' })).toHaveAttribute('href', '/continuity-plans/events?group=11')
    expect(screen.getByRole('link', { name: 'Night of the Owls' })).toHaveAttribute('href', '/continuity-plans/events?group=12')
  })

  it('renders exactly the memberships the parent resolved for this card', () => {
    renderCard(createMockThread({ id: 27 }), {
      crossoverGroups: [{ id: 31, name: 'Blackest Night' }],
    })

    expect(screen.getByRole('link', { name: 'Blackest Night' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Rotworld' })).not.toBeInTheDocument()
  })

  it('shows a crossover loading state without inventing empty membership', () => {
    renderCard(createMockThread(), { crossoverGroups: [], crossoverGroupsLoading: true })

    expect(screen.getByText('Loading crossovers…')).toBeInTheDocument()
    expect(screen.queryByRole('region', { name: 'Crossovers' })).not.toBeInTheDocument()
  })

  it('shows a non-blocking crossover error state when membership loading fails', () => {
    renderCard(createMockThread(), { crossoverGroups: [], crossoverGroupsError: true })

    expect(screen.getByText('Crossovers unavailable')).toBeInTheDocument()
    expect(screen.getByText('Test Thread')).toBeInTheDocument()
  })

  it('keeps the empty crossover state visually quiet once loading completes', () => {
    renderCard(createMockThread(), { crossoverGroups: [], crossoverGroupsLoading: false })

    expect(screen.queryByText('Loading crossovers…')).not.toBeInTheDocument()
    expect(screen.queryByText('Crossovers unavailable')).not.toBeInTheDocument()
    expect(screen.queryByRole('region', { name: 'Crossovers' })).not.toBeInTheDocument()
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
      'onMoveToFront', 'onMoveToBack', 'onReposition', 'onEdit', 'onDelete',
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
    await user.click(screen.getByTestId('mock-position-dependencies'))
    expect(callbacks.onDependencies).toHaveBeenCalledTimes(2)
    })
    
    it('exercises PositionMenu descendants and confirms onCardClick is not invoked', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      const onDependencies = vi.fn()
      const onMoveToFront = vi.fn()
      const onMoveToBack = vi.fn()
      const onEdit = vi.fn()
      const onDelete = vi.fn()
      
      renderCard(createMockThread(), { onCardClick, onDependencies, onMoveToFront, onMoveToBack, onEdit, onDelete })

      // Test PositionMenu buttons using specific testids
      const moveToFrontBtn = screen.getByTestId('mock-position-move-to-front')
      const moveToBackBtn = screen.getByTestId('mock-position-move-to-back')
      const editBtn = screen.getByTestId('mock-position-edit')
      const dependenciesBtn = screen.getByTestId('mock-position-dependencies')
      const deleteBtn = screen.getByTestId('mock-position-delete')
      
      // Test Move to Front
      await user.click(moveToFrontBtn)
      expect(onMoveToFront).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
      
      // Reset mocks
      vi.clearAllMocks()
      
      // Test Move to Back
      await user.click(moveToBackBtn)
      expect(onMoveToBack).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
      
      // Reset mocks
      vi.clearAllMocks()
      
      // Test Edit
      await user.click(editBtn)
      expect(onEdit).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
      
      // Reset mocks
      vi.clearAllMocks()
      
      // Test Dependencies
      await user.click(dependenciesBtn)
      expect(onDependencies).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
      
      // Reset mocks
      vi.clearAllMocks()
      
      // Test Delete
      await user.click(deleteBtn)
      expect(onDelete).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
    })
    
    it('exercises QueueThreadActions descendants and confirms onCardClick is not invoked', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      renderCard(createMockThread(), {
        onCardClick,
        snoozeLabel: 'Snooze',
        snoozeIcon: '😴',
      })

      const actionsContainer = screen.getByRole('group', { name: /Actions for Test Thread/i })

      const readButton = actionsContainer.querySelector('button[aria-label="Read & Rate"]')

      // SAFETY: the queried node is the element the component rendered under test
      await user.click(readButton as HTMLElement)
      expect(screen.getByTestId('mock-queue-next-issue')).toBeInTheDocument()
      expect(onCardClick).not.toHaveBeenCalled()
    })

    it('exercises PositionMenu descendants (Edit, Snooze, Delete) and confirms onCardClick is not invoked', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      const onEdit = vi.fn()
      const onSnooze = vi.fn()
      const onDelete = vi.fn()

      renderCard(createMockThread(), {
        onCardClick,
        onEdit,
        onSnooze,
        onDelete,
        snoozeLabel: 'Snooze',
        snoozeIcon: '😴',
      })

      const editBtn = screen.getByTestId('mock-position-edit')
      const snoozeBtn = screen.getByTestId('mock-position-snooze')
      const deleteBtn = screen.getByTestId('mock-position-delete')

      await user.click(editBtn)
      expect(onEdit).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()

      vi.clearAllMocks()

      await user.click(snoozeBtn)
      expect(onSnooze).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()

      vi.clearAllMocks()

      await user.click(deleteBtn)
      expect(onDelete).toHaveBeenCalledTimes(1)
      expect(onCardClick).not.toHaveBeenCalled()
    })
    
    it('exercises CrossoverTags links and confirms onCardClick is not invoked', async () => {
      const user = userEvent.setup()
      const onCardClick = vi.fn()
      
      renderCard(createMockThread({ 
        id: 1, 
        title: 'Test Thread with Crossovers' 
      }), { 
        onCardClick,
        crossoverGroups: [
          { id: 11, name: 'Rotworld' },
          { id: 12, name: 'Night of the Owls' },
        ]
      })

      // Test CrossoverTags links
      const rotworldLink = screen.getByRole('link', { name: 'Rotworld' })
      const nightOfOwlsLink = screen.getByRole('link', { name: 'Night of the Owls' })
      
      // Test Rotworld link
      await user.click(rotworldLink)
      expect(onCardClick).not.toHaveBeenCalled()
      
      // Test Night of the Owls link
      await user.click(nightOfOwlsLink)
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

    it('renders snooze button in PositionMenu with aria-disabled when not the pending thread', () => {
      renderCard(createMockThread(), {
        snoozeDisabled: true,
        snoozeLabel: 'Snooze',
        snoozeIcon: '😴',
      })

      const snoozeButton = screen.getByTestId('mock-position-snooze')
      expect(snoozeButton).toBeDisabled()
    })

    it('renders snooze button in PositionMenu without aria-disabled when enabled', () => {
      renderCard(createMockThread(), {
        snoozeDisabled: false,
        snoozeLabel: 'Snooze',
        snoozeIcon: '😴',
      })

      const snoozeButton = screen.getByTestId('mock-position-snooze')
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
      expect(screen.queryByTestId('mock-map-series-dialog')).not.toBeInTheDocument()

      await user.click(screen.getByTestId('queue-map-series-btn'))

      expect(screen.getByTestId('mock-map-series-dialog')).toBeInTheDocument()
      expect(screen.getByTestId('mock-map-series-thread')).toHaveTextContent('Test Thread')
      expect(onCardClick).not.toHaveBeenCalled()

      await user.click(screen.getByTestId('mock-map-series-done'))

      expect(screen.queryByTestId('mock-map-series-dialog')).not.toBeInTheDocument()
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
      expect(screen.queryByTestId('mock-map-series-dialog')).not.toBeInTheDocument()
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