/**
 * Night Shift A2 quiet application chrome (#6043).
 *
 * These are behavior plus contract tests: reordering the queue and its
 * confirmation must keep their accessible names and callbacks, while the
 * shared secondary treatment stays unfilled, non-danger and token-bound.
 */
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { fireEvent, render, screen } from '@testing-library/react'
import { MemoryRouter } from 'react-router-dom'
import { describe, expect, it, vi } from 'vitest'
import { QueueControls } from '../pages/QueuePage/QueueControls'
import ShuffleQueueDialog from '../pages/QueuePage/ShuffleQueueDialog'
import { ThreadPool } from '../pages/RollPage/components/ThreadPool'
import type { RollBootstrapThread } from '../types/rollBootstrap'
import type { QueueSortBy } from '../pages/QueuePage/useQueueFilters'

function readSource(relativePath: string): string {
  return readFileSync(resolve(process.cwd(), relativePath), 'utf8')
}

const controlProps = {
  activeCount: 5,
  resultCountText: '5 of 5 series',
  shuffleDisabled: false,
  shufflePending: false,
  onShuffle: vi.fn(),
  onCreateThread: vi.fn(),
  onAddFromComicVine: vi.fn(),
  onBulkMapSeries: vi.fn(),
  // SAFETY: 'position' is one of the three valid QueueSortBy options.
  sortBy: 'position' as QueueSortBy,
  onSearchChange: vi.fn(),
  searchQuery: '',
  onSortChange: vi.fn(),
  browseFilter: 'all' as const,
  onBrowseFilterChange: vi.fn(),
}

const pool: RollBootstrapThread[] = [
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
  it('keeps Queue shuffle a reachable secondary action, not a danger control', () => {
    const onShuffle = vi.fn()
    render(<QueueControls {...controlProps} onShuffle={onShuffle} />)

    const shuffle = screen.getByRole('button', { name: 'Shuffle' })
    expect(shuffle.className).toContain('action-quiet')
    expect(shuffle.className).not.toContain('theme-danger')
    expect(shuffle.className).not.toContain('bg-[var(--theme-bg-panel)]')

    fireEvent.click(shuffle)
    expect(onShuffle).toHaveBeenCalledTimes(1)

    const unselectedSort = screen.getByRole('button', { name: 'Title' })
    expect(unselectedSort.className).toContain('action-quiet')
  })

  it('keeps the Roll pool shuffle quiet and callable', () => {
    const onShuffle = vi.fn()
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
          onShuffle={onShuffle}
          unsnoozeIsPending={false}
          shuffleIsPending={false}
        />
      </MemoryRouter>,
    )

    const shuffle = screen.getByRole('button', { name: /shuffle queue/i })
    expect(shuffle.className).toContain('action-quiet')
    expect(shuffle.className).not.toContain('theme-danger')
    fireEvent.click(shuffle)
    expect(onShuffle).toHaveBeenCalledTimes(1)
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
    expect(confirm).toHaveAccessibleName('Shuffle Queue')
    expect(confirm.className).toContain('action-quiet')
    expect(confirm.className).toContain('action-quiet-emphasis')
    expect(confirm.className).not.toContain('bg-[var(--theme-danger)]')

    fireEvent.click(confirm)
    expect(onConfirm).toHaveBeenCalledTimes(1)
  })
})

describe('shared quiet chrome contract (#6043)', () => {
  it('binds the shared quiet action to semantic roles only', () => {
    const css = readSource('src/styles.css')
    const quietBlock = css.slice(css.indexOf('.action-quiet {'), css.indexOf('.form-control {'))
    expect(quietBlock).toContain('background: transparent;')
    expect(quietBlock).toContain('border: 1px solid var(--theme-border);')
    expect(quietBlock).toContain('color: var(--theme-text-muted);')
    expect(quietBlock).toContain('background: var(--theme-bg-hover);')
    expect(quietBlock).toContain('border-color: var(--theme-focus-ring);')
    expect(quietBlock).not.toContain('--theme-danger')
    expect(quietBlock).not.toMatch(/#[0-9a-fA-F]{3,8}/)

    const glow = css.slice(css.indexOf('.text-glow {'), css.indexOf('.text-glow {') + 180)
    expect(glow).toContain('text-shadow: none;')

    const rating = css.slice(css.indexOf('#rating-value {'), css.indexOf('}', css.indexOf('#rating-value {')) + 1)
    expect(rating).toContain('font-weight: 900;')
    expect(rating).not.toContain('text-shadow')
  })

  it('records the hover-role, shared-focus and rating-readout rules in the grammar', () => {
    const grammar = readSource('../docs/FRONTEND_VISUAL_GRAMMAR.md')
    expect(grammar).toContain('`--theme-bg-hover` is an interactive role')
    expect(grammar).toContain('Shared primitives own their own focus visibility')
    expect(grammar).toContain('the rating readout is not a light source')
  })

  it('removes the large decorative Roll halo and the sidebar filled logout', () => {
    const roll = readSource('src/pages/RollPage/index.tsx')
    expect(roll).not.toContain('blur-[100px]')
    expect(roll).not.toContain('blur-[120px]')
    expect(roll).not.toContain('bg-[var(--theme-comic-accent)]/15')

    const navigation = readSource('src/components/Navigation.tsx')
    expect(navigation).toContain('action-quiet mt-2 w-full rounded-lg')

    const grammar = readSource('../docs/FRONTEND_VISUAL_GRAMMAR.md')
    expect(grammar).toContain('.action-quiet')
    expect(grammar).toContain('.action-quiet-emphasis')
  })
})
