import { fireEvent, render, screen } from '../test/renderWithQueryClient'
import { describe, expect, it } from 'vitest'
import DependencyFlowchart from '../components/DependencyFlowchart'

const makeThread = (id: number) => ({ id, title: `Thread ${id} with a long title`, issues_remaining: 1, total_issues: 2, next_unread_issue_id: null, reading_progress: null, queue_position: id, status: 'active', is_blocked: id === 2, blocking_reasons: [], created_at: 'now' })

describe('DependencyFlowchart', () => {
  it('renders empty state and interactive graph controls', () => {
    const empty = render(<DependencyFlowchart threads={[]} dependencies={[]} blockedIds={new Set()} />)
    expect(empty.getByTestId('flowchart-empty')).toBeInTheDocument()
    empty.unmount()
    // SAFETY: test fixtures use partial thread and dependency shapes
    const view = render(<DependencyFlowchart threads={[makeThread(1), makeThread(2)] as never} dependencies={[{ id: 'd', source_id: 1, target_id: 2, created_at: 'now', isBlocking: true } as never]} blockedIds={new Set([2])} issueNodes={[]} />)
    const svg = view.getByTestId('flowchart-svg')
    fireEvent.wheel(svg, { deltaY: -100, clientX: 10, clientY: 10 })
    fireEvent.wheel(svg, { deltaY: 100, clientX: 10, clientY: 10 })
    fireEvent.mouseDown(svg, { clientX: 10, clientY: 10 }); fireEvent.mouseMove(svg, { clientX: 20, clientY: 30 }); fireEvent.mouseUp(svg)
    fireEvent.mouseEnter(view.getByTestId('flowchart-node-2'), { clientX: 20, clientY: 30 })
    expect(view.getByTestId('flowchart-tooltip')).toHaveTextContent('blocked')
    fireEvent.mouseLeave(view.getByTestId('flowchart-node-2'))
    fireEvent.click(view.getByRole('button', { name: 'Zoom in' }))
    fireEvent.click(view.getByRole('button', { name: 'Zoom out' }))
    fireEvent.click(view.getByRole('button', { name: 'Reset view' }))
    fireEvent.mouseDown(view.getByTestId('flowchart-node-1'), { clientX: 20, clientY: 20 })
    fireEvent.mouseMove(svg, { clientX: 30, clientY: 35 }); fireEvent.mouseUp(svg)
    expect(view.getByTestId('flowchart-edge-1-2')).toBeInTheDocument()
    fireEvent.mouseEnter(view.getByTestId('flowchart-node-1'), { clientX: 2, clientY: 3 })
    fireEvent.mouseDown(view.getByTestId('flowchart-node-1'), { clientX: 2, clientY: 3 })
    fireEvent.mouseLeave(view.getByTestId('flowchart-node-1'))
  })

  it('shows pagination for large graphs', () => {
    const threads = Array.from({ length: 101 }, (_, index) => makeThread(index + 1))
    // SAFETY: test fixtures use partial thread shapes
    render(<DependencyFlowchart threads={threads as never} dependencies={[]} blockedIds={new Set()} />)
    expect(screen.getByTestId('flowchart-warning')).toBeInTheDocument()
    expect(screen.getByText('1/3')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Next page' }))
    expect(screen.getByText('2/3')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Previous page' }))
    expect(screen.getByText('1/3')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Previous page' }))
    fireEvent.click(screen.getByRole('button', { name: 'Next page' }))
    fireEvent.click(screen.getByRole('button', { name: 'Next page' }))
    expect(screen.getByText('3/3')).toBeInTheDocument()
  })

  it('renders issue nodes and filters issue-level edges by parent visibility', () => {
    const issueNodes = [
      { id: -1, title: 'Source #1', x: 0, y: 0, isBlocked: false, isIssueNode: true, parentThreadId: 1 },
      { id: -2, title: 'Target #2', x: 0, y: 0, isBlocked: true, isIssueNode: true, parentThreadId: 2 },
      { id: -3, title: 'Hidden', x: 0, y: 0, isBlocked: false, isIssueNode: true, parentThreadId: 99 },
    ]
    // SAFETY: test fixtures use partial thread, dependency, and issue-node shapes
    const view = render(<DependencyFlowchart
      threads={[makeThread(1), makeThread(2)] as never}
      dependencies={[
        { id: 'issue', source_id: -1, target_id: -2, created_at: 'now', is_issue_level: true } as never,
        { id: 'missing', source_id: 1, target_id: 99, created_at: 'now' } as never,
      ]}
      blockedIds={new Set([2])}
      issueNodes={issueNodes as never}
    />)
    expect(view.getByTestId('flowchart-node--1')).toBeInTheDocument()
    expect(view.getByTestId('flowchart-node--2')).toBeInTheDocument()
    expect(view.queryByTestId('flowchart-node--3')).not.toBeInTheDocument()
    expect(view.getByTestId('flowchart-edge--1--2')).toBeInTheDocument()
    expect(view.queryByTestId('flowchart-edge-1-99')).not.toBeInTheDocument()
    const svg = view.getByTestId('flowchart-svg')
    fireEvent.mouseDown(svg, { clientX: 1, clientY: 1 })
    fireEvent.mouseMove(svg, { clientX: 10, clientY: 20 })
    fireEvent.mouseUp(svg)
  })

  it('ignores issue-level edges without visible parent metadata and handles missing drag targets', () => {
    // SAFETY: test fixtures use partial thread, dependency, and issue-node shapes
    const view = render(<DependencyFlowchart
      threads={[makeThread(1)] as never}
      dependencies={[{ id: 'orphan', source_id: -10, target_id: -11, is_issue_level: true, created_at: 'now' } as never]}
      blockedIds={new Set()}
      issueNodes={[{ id: -10, title: 'Orphan', x: 0, y: 0, isBlocked: false, isIssueNode: true } as never]}
    />)
    const svg = view.getByTestId('flowchart-svg')
    fireEvent.mouseDown(svg, { clientX: 1, clientY: 1 })
    fireEvent.mouseMove(svg, { clientX: 2, clientY: 2 })
    fireEvent.mouseUp(svg)
    expect(view.queryByTestId('flowchart-edge--10--11')).not.toBeInTheDocument()
  })

  it('covers zoom limits, issue-node geometry, and drag cancellation paths', () => {
    // SAFETY: test fixtures use partial thread, dependency, and issue-node shapes
    const view = render(<DependencyFlowchart
      threads={[makeThread(1), makeThread(2)] as never}
      dependencies={[{
        id: 'issue-blocking', source_id: -1, target_id: -2, created_at: 'now',
        is_issue_level: true, isBlocking: true,
      } as never]}
      blockedIds={new Set([2])}
      issueNodes={[
        { id: -1, title: 'Prerequisite #1', x: 0, y: 0, isBlocked: false, isIssueNode: true, parentThreadId: 1 },
        { id: -2, title: 'Target #2', x: 0, y: 0, isBlocked: true, isIssueNode: true, parentThreadId: 2 },
      ] as never}
    />)
    const svg = view.getByTestId('flowchart-svg')
    for (let i = 0; i < 20; i += 1) fireEvent.click(view.getByRole('button', { name: 'Zoom in' }))
    for (let i = 0; i < 20; i += 1) fireEvent.click(view.getByRole('button', { name: 'Zoom out' }))
    fireEvent.mouseEnter(view.getByTestId('flowchart-node--1'), { clientX: 4, clientY: 5 })
    fireEvent.mouseDown(view.getByTestId('flowchart-node--1'), { clientX: 4, clientY: 5 })
    fireEvent.mouseMove(svg, { clientX: 40, clientY: 50 })
    fireEvent.mouseUp(svg)
    fireEvent.mouseDown(view.getByTestId('flowchart-node--1'), { clientX: 4, clientY: 5 })
    fireEvent.mouseLeave(view.getByTestId('flowchart-node--1'))
    expect(view.getByTestId('flowchart-edge--1--2')).toBeInTheDocument()
  })

  it('handles missing SVG geometry and stale dragged nodes safely', () => {
    // SAFETY: test fixtures use partial thread shapes
    const view = render(<DependencyFlowchart
      threads={[makeThread(1), makeThread(2)] as never}
      dependencies={[]}
      blockedIds={new Set()}
    />)
    const svg = view.getByTestId('flowchart-svg')
    const node = view.getByTestId('flowchart-node-1')
    Object.defineProperty(svg, 'getBoundingClientRect', { configurable: true, value: () => undefined })
    fireEvent.mouseDown(node, { clientX: 1, clientY: 1 })
    fireEvent.mouseMove(svg, { clientX: 4, clientY: 5 })
    fireEvent.mouseEnter(node, { clientX: 4, clientY: 5 })
    // SAFETY: test fixtures use partial thread shapes
    view.rerender(<DependencyFlowchart threads={[makeThread(2)] as never} dependencies={[]} blockedIds={new Set()} />)
    fireEvent.mouseMove(view.getByTestId('flowchart-svg'), { clientX: 8, clientY: 9 })
  })

  it('renders the blocked-node lock as a visible inline SVG icon, not a text glyph (#6366)', () => {
    // SAFETY: test fixtures use partial thread shapes
    const view = render(<DependencyFlowchart threads={[makeThread(1), makeThread(2)] as never} dependencies={[]} blockedIds={new Set([2])} />)
    const blockedNode = view.getByTestId('flowchart-node-2')
    const lockGroup = blockedNode.querySelector('g[aria-hidden="true"]')
    expect(lockGroup, 'blocked thread node must render the lock marker').not.toBeNull()
    // currentColor resolves to the group's color attribute so the lock is
    // visible on the dark Night Shift node fill (contrast guarded in
    // nightShiftContrast.test.ts).
    expect(lockGroup?.getAttribute('color')).toBe('var(--theme-warning)')
    const lockSvg = lockGroup?.querySelector('svg')
    expect(lockSvg).not.toBeNull()
    expect(lockSvg?.getAttribute('stroke')).toBe('currentColor')
    expect(lockSvg?.getAttribute('fill')).toBe('none')
    // No emoji/text glyph remains in the node.
    expect(blockedNode.textContent).not.toMatch(/[\p{Extended_Pictographic}\p{Emoji_Presentation}]/u)
    // Unblocked nodes render no lock.
    expect(view.getByTestId('flowchart-node-1').querySelector('svg')).toBeNull()
  })

  it('renders a non-blocking thread edge without a blocking marker', () => {
    // SAFETY: test fixtures use partial thread and dependency shapes
    const view = render(<DependencyFlowchart
      threads={[makeThread(1), makeThread(2)] as never}
      dependencies={[{ id: 'related', source_id: 1, target_id: 2, created_at: 'now', isBlocking: false } as never]}
      blockedIds={new Set()}
    />)
    expect(view.getByTestId('flowchart-edge-1-2')).toHaveAttribute('marker-end', 'url(#arrowhead)')
  })
})
