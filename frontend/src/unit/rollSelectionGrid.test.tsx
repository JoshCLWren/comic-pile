import { act, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { GridHighlightAnimation, gridCandidatesFromPool } from '../pages/RollPage/selectionAnimations/GridHighlightAnimation'
import type { RollPoolThread } from '../types/roll'
import type { IssueCard } from '../services/issueCardsApi'

function makeThread(id: number, title: string, issueNumber: string): RollPoolThread {
  // SAFETY: test fixture; only fields read by gridCandidatesFromPool are meaningful.
  return {
    id,
    title,
    issue_number: issueNumber,
    next_unread_issue_id: id * 10,
    next_unread_issue_number: issueNumber,
    queue_position: id,
    status: 'active',
    total_issues: 1,
    reading_progress: 'in_progress',
    issue_id: id * 10,
  } as RollPoolThread
}

function makeCard(issueId: number, threadId: number, threadTitle: string, issueNumber: string): IssueCard {
  // SAFETY: test fixture; only fields read by gridCandidatesFromPool are meaningful.
  return {
    issue_id: issueId,
    thread_id: threadId,
    thread_title: threadTitle,
    issue_number: issueNumber,
    status: 'unread',
    mapping_state: 'unmapped',
    has_confirmed_identity: false,
    cover_image_url: null,
  } as IssueCard
}

describe('GridHighlightAnimation', () => {
  beforeEach(() => {
    vi.useFakeTimers()
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('builds candidates from pool in stable order', () => {
    const pool = [makeThread(2, 'Beta', '2'), makeThread(1, 'Alpha', '1')]
    const cards = new Map<number, IssueCard>([
      [20, makeCard(20, 2, 'Beta', '2')],
      [10, makeCard(10, 1, 'Alpha', '1')],
    ])
    expect(gridCandidatesFromPool(pool, cards).map((c) => c.threadId)).toEqual([2, 1])
  })

  it('settles on the pre-decided winner after highlight travel', () => {
    const candidates = [
      { threadId: 1, title: 'One', issueNumber: '1', coverImageUrl: null },
      { threadId: 2, title: 'Two', issueNumber: '2', coverImageUrl: null },
      { threadId: 3, title: 'Three', issueNumber: '3', coverImageUrl: null },
    ]

    render(
      <GridHighlightAnimation
        candidates={candidates}
        winnerThreadId={2}
        reducedMotion={false}
        isRolling={true}
      />,
    )

    const grid = screen.getByTestId('selection-animation-grid')
    expect(grid).toHaveAttribute('data-selection-animation', 'grid')

    // Not settled immediately.
    expect(grid.getAttribute('data-settled')).toBe('false')

    act(() => {
      vi.advanceTimersByTime(2000)
    })

    expect(grid.getAttribute('data-settled')).toBe('true')
    const winner = grid.querySelector('[data-thread-id="2"]')
    expect(winner).not.toBeNull()
    expect(winner?.getAttribute('data-selected')).toBe('true')
    expect(winner?.getAttribute('data-highlighted')).toBe('true')
    expect(winner?.textContent).toContain('Selected')

    // Non-winners are not selected.
    expect(grid.querySelector('[data-thread-id="1"]')?.getAttribute('data-selected')).toBe('false')
    expect(grid.querySelector('[data-thread-id="3"]')?.getAttribute('data-selected')).toBe('false')
  })

  it('shows static winner immediately in reduced motion with no travel', () => {
    const candidates = [
      { threadId: 10, title: 'Alpha', issueNumber: '1', coverImageUrl: null },
      { threadId: 20, title: 'Beta', issueNumber: '2', coverImageUrl: null },
      { threadId: 30, title: 'Gamma', issueNumber: '3', coverImageUrl: null },
    ]

    render(
      <GridHighlightAnimation
        candidates={candidates}
        winnerThreadId={30}
        reducedMotion={true}
        isRolling={true}
      />,
    )

    const grid = screen.getByTestId('selection-animation-grid')
    expect(grid.getAttribute('data-settled')).toBe('true')

    const winner = grid.querySelector('[data-thread-id="30"]')
    expect(winner?.getAttribute('data-selected')).toBe('true')
    expect(winner?.getAttribute('data-highlighted')).toBe('true')
    expect(winner?.textContent).toContain('Selected')

    // No timers pending / no travel after time passes.
    act(() => {
      vi.advanceTimersByTime(2000)
    })
    expect(grid.querySelector('[data-thread-id="10"]')?.getAttribute('data-selected')).toBe('false')
    expect(grid.querySelector('[data-thread-id="30"]')?.getAttribute('data-selected')).toBe('true')
  })
})
