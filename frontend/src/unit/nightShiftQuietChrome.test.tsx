/**
 * Night Shift A2 quiet application chrome (#6043).
 *
 * These are behavior plus contract tests: reordering the queue and its
 * confirmation must keep their accessible names and callbacks, while the
 * shared secondary treatment stays unfilled, non-danger and token-bound.
 */
import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'
import { QueueControls } from '../pages/QueuePage/QueueControls'
import ShuffleQueueDialog from '../pages/QueuePage/ShuffleQueueDialog'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import type { RollPoolThread } from '../types/roll'
import type { QueueSortBy } from '../pages/QueuePage/useQueueFilters'


const controlProps = {
  activeCount: 5,
  resultCountText: '5 of 5 series',
  shuffleDisabled: false,
  shufflePending: false,
  onShuffle: vi.fn(),
  onAddSeries: vi.fn(),
  onBulkMapSeries: vi.fn(),
  // SAFETY: 'position' is one of the three valid QueueSortBy options.
  sortBy: 'position' as QueueSortBy,
  onSearchChange: vi.fn(),
  searchQuery: '',
  onSortChange: vi.fn(),
  browseFilter: 'all' as const,
  onBrowseFilterChange: vi.fn(),
  // SAFETY: this fixture applies no tag selection, so the empty list is the
  // unfiltered selection the control accepts.
  tagIds: [] as number[],
  onToggleTag: vi.fn(),
  onClearTags: vi.fn(),
}

const pool: RollPoolThread[] = [
  {
    id: 1,
    title: 'The Amazing Spider-Man',
    issue_number: '1',
    route_labels: [],
  },
  {
    id: 2,
    title: 'Batman',
    issue_number: '1',
    route_labels: [],
  },
]

describe('quiet secondary actions (#6043)', () => {
  it('keeps Queue maintenance reachable through the quiet More menu, not a danger control', () => {
    const onShuffle = vi.fn()
    render(<QueueControls {...controlProps} onShuffle={onShuffle} />)

    const more = screen.getByRole('button', { name: 'More' })
    expect(more.className).toContain('action-quiet')
    expect(more.className).not.toContain('theme-danger')
    expect(more.className).not.toContain('bg-[var(--theme-bg-panel)]')

    fireEvent.click(more)
    fireEvent.click(screen.getByRole('menuitem', { name: /shuffle/i }))
    expect(onShuffle).toHaveBeenCalledTimes(1)

    const unselectedSort = screen.getByRole('button', { name: 'Title' })
    expect(unselectedSort.className).toContain('action-quiet')
  })

  it('keeps Shuffle My Comics out of the Roll pool row (#6939)', () => {
    render(
      <MemoryRouter>
        <ThreadPool
          pool={pool}
          dieSize={20}
          isRatingView={false}
          selectedThreadId={null}
          snoozedThreads={[]}
          snoozedExpanded={false}
          onThreadClick={vi.fn()}
          onUnsnooze={vi.fn()}
          onToggleSnoozed={vi.fn()}
          unsnoozeIsPending={false}
        />
      </MemoryRouter>,
    )

    // Shuffle My Comics now lives in the Roll header's More Roll actions menu.
    expect(screen.queryByRole('button', { name: /shuffle my comics/i })).not.toBeInTheDocument()
  })

  it('confirms a shuffle with comic emphasis instead of danger styling', () => {
    const onConfirm = vi.fn()
    const onCancel = vi.fn()
    render(
      <ShuffleQueueDialog
        isOpen
        seriesCount={2}
        isPending={false}
        onConfirm={onConfirm}
        onCancel={onCancel}
      />,
    )

    const confirm = screen.getByTestId('confirm-shuffle-queue')
    expect(confirm).toHaveAccessibleName('Shuffle My Comics')
    expect(confirm.className).toContain('action-quiet')
    expect(confirm.className).toContain('action-quiet-emphasis')
    expect(confirm.className).not.toContain('bg-[var(--theme-danger)]')

    fireEvent.click(confirm)
    expect(onConfirm).toHaveBeenCalledTimes(1)
  })
})

