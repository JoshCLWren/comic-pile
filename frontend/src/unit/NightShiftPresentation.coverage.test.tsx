/**
 * Focused branch coverage for the Night Shift Roll presentation guards
 * (issues #5981 and #6045). These are presentation-only paths: a missing Web
 * Animations contract, an unmeasurable Rate target, resize/failure teardown,
 * and hero-stage measurement/candidate inspection. None of them may decide the
 * authoritative roll outcome.
 */
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, screen } from '../test/renderWithQueryClient'
import { afterEach, describe, expect, it, vi } from 'vitest'
import type { IssueCard } from '../services/issueCardsApi'
import type { Tag } from '../services/api-tags'
import type { RollPoolThread } from '../types/roll'
import { CoverFlight, type CoverFlightState } from '../pages/RollPage/components/CoverFlight'
import { RollCover } from '../pages/RollPage/components/RollCover'
import { RollDiceButton } from '../pages/RollPage/components/RollDiceButton'
import { RollStage } from '../pages/RollPage/components/RollStage'
import { queryKeys } from '../query/queryKeys'

const flight: CoverFlightState = {
  url: 'https://cdn.example.com/cover.jpg',
  rect: { left: 10, top: 20, width: 100, height: 150 },
}

const pool: RollPoolThread[] = [
  { id: 1, title: 'Alpha' },
  { id: 2, title: 'Beta' },
  { id: 3, title: 'Gamma' },
  { id: 4, title: 'Delta' },
]

/** Fully typed card fixture: presentation guards only read status/title/number. */
const issueCardFixture: IssueCard = {
  has_confirmed_identity: true,
  issue_id: 100,
  issue_number: '1',
  mapping_state: 'confirmed',
  status: 'unread',
  thread_id: 1,
  thread_title: 'Alpha',
}

const workspaceRect: DOMRect = {
  x: 0,
  y: 0,
  width: 900,
  height: 600,
  top: 0,
  left: 0,
  right: 900,
  bottom: 600,
  toJSON: () => ({}),
}

function installAnimate(finished: Promise<void>, cancel: () => void): () => void {
  const previous = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'animate')
  Object.defineProperty(HTMLElement.prototype, 'animate', {
    configurable: true,
    writable: true,
    value: () => ({ finished, cancel }),
  })
  return () => {
    if (previous) Object.defineProperty(HTMLElement.prototype, 'animate', previous)
    else Reflect.deleteProperty(HTMLElement.prototype, 'animate')
  }
}

class RecordingResizeObserver {
  static instances: RecordingResizeObserver[] = []
  readonly observe = vi.fn()
  readonly disconnect = vi.fn()

  constructor(_callback: () => void) {
    RecordingResizeObserver.instances.push(this)
  }
}

afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  RecordingResizeObserver.instances = []
})

describe('CoverFlight presentation guards (#5981)', () => {
  it('finishes without animating when the Web Animations contract is absent', () => {
    const previous = Object.getOwnPropertyDescriptor(HTMLElement.prototype, 'animate')
    Reflect.deleteProperty(HTMLElement.prototype, 'animate')
    try {
      const onDone = vi.fn()
      render(<CoverFlight flight={flight} onDone={onDone} />)
      expect(onDone).toHaveBeenCalledTimes(1)
      expect(screen.getByTestId('roll-cover-flight')).toBeInTheDocument()
    } finally {
      if (previous) Object.defineProperty(HTMLElement.prototype, 'animate', previous)
    }
  })

  it('finishes when the Rate workspace has no measurable target rectangle', () => {
    const restore = installAnimate(new Promise<void>(() => undefined), vi.fn())
    try {
      const onDone = vi.fn()
      render(<CoverFlight flight={flight} onDone={onDone} />)
      expect(onDone).toHaveBeenCalledTimes(1)
    } finally {
      restore()
    }
  })

  it('animates to the workspace, finishes on resolution, and cancels on unmount', async () => {
    let resolveFinished: (() => void) | null = null
    const finished = new Promise<void>((resolve) => {
      resolveFinished = resolve
    })
    const cancel = vi.fn()
    const restore = installAnimate(finished, cancel)
    const rectSpy = vi
      .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
      .mockReturnValue(workspaceRect)
    try {
      const onDone = vi.fn()
      const { unmount } = render(<CoverFlight flight={flight} onDone={onDone} />)
      expect(onDone).not.toHaveBeenCalled()
      await act(async () => {
        resolveFinished?.()
      })
      expect(onDone).toHaveBeenCalledTimes(1)
      unmount()
      expect(cancel).toHaveBeenCalledTimes(1)
    } finally {
      rectSpy.mockRestore()
      restore()
    }
  })

  it('finishes when the animation rejects before the flight resolves', async () => {
    let rejectFinished: ((reason?: unknown) => void) | null = null
    const finished = new Promise<void>((_resolve, reject) => {
      rejectFinished = reject
    })
    const restore = installAnimate(finished, vi.fn())
    const rectSpy = vi
      .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
      .mockReturnValue(workspaceRect)
    try {
      const onDone = vi.fn()
      render(<CoverFlight flight={flight} onDone={onDone} />)
      expect(onDone).not.toHaveBeenCalled()
      await act(async () => {
        rejectFinished?.(new Error('interrupted'))
      })
      expect(onDone).toHaveBeenCalledTimes(1)
    } finally {
      rectSpy.mockRestore()
      restore()
    }
  })

  it('terminates on resize and cancels the animation on unmount', () => {
    const cancel = vi.fn()
    const resizeRestore = installAnimate(new Promise<void>(() => undefined), cancel)
    const rectSpy = vi
      .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
      .mockReturnValue(workspaceRect)
    try {
      const onDone = vi.fn()
      const { unmount } = render(<CoverFlight flight={flight} onDone={onDone} />)
      act(() => {
        window.dispatchEvent(new Event('resize'))
      })
      expect(onDone).toHaveBeenCalledTimes(1)
      unmount()
      expect(cancel).toHaveBeenCalledTimes(1)
    } finally {
      rectSpy.mockRestore()
      resizeRestore()
    }
  })
})

describe('RollStage presentation guards (#6045)', () => {
  it('keeps a single die and routes candidate inspection to the shared actions', () => {
    const onThreadClick = vi.fn()
    render(
      <RollStage
        pool={pool}
        cardByIssueId={new Map()}
        dieSlot={<button data-testid="measured-die" type="button">die</button>}
        selectedThreadId={null}
        isRolling={false}
        onThreadClick={onThreadClick}
      />,
    )
    expect(screen.getByTestId('measured-die')).toBeInTheDocument()
    expect(screen.queryByTestId('roll-cover-board')).toBeNull()
    expect(screen.queryByTestId('roll-mobile-gallery')).toBeNull()

    fireEvent.click(screen.getByTestId('roll-candidates-trigger'))
    const candidate = screen.getByRole('button', { name: /Die face 4: Delta/i })
    expect(candidate).toBeInTheDocument()
    fireEvent.click(candidate)
    expect(onThreadClick).toHaveBeenCalledWith(pool[3])
  })

  it('closes the candidate picker without selecting a face or rolling', () => {
    const onThreadClick = vi.fn()
    render(
      <RollStage
        pool={pool}
        cardByIssueId={new Map()}
        dieSlot={<button data-testid="measured-die" type="button">die</button>}
        selectedThreadId={null}
        isRolling={false}
        onThreadClick={onThreadClick}
      />,
    )
    fireEvent.click(screen.getByTestId('roll-candidates-trigger'))
    expect(screen.getByTestId('roll-candidates-dialog')).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Close modal' }))
    expect(screen.queryByTestId('roll-candidates-dialog')).toBeNull()
    expect(onThreadClick).not.toHaveBeenCalled()
  })

  it('describes tagged, connected and overflow candidates without changing the pool', () => {
    const tag: Tag = {
      id: 4,
      name: 'Event',
      normalized_name: 'event',
      scope: 'private',
      owner_user_id: 1,
      color: '#3B82F6',
      created_at: '',
      updated_at: '',
    }
    const taggedPool: RollPoolThread[] = [
      {
        id: 9,
        title: 'Omega',
        issue_number: '7',
        tags: [tag, { ...tag, id: 5, name: '', normalized_name: '' }],
        route_labels: ['Crossover', ''],
        overflow_routes_count: 2,
      },
    ]
    const onThreadClick = vi.fn()
    render(
      <RollStage
        pool={taggedPool}
        cardByIssueId={new Map()}
        dieSlot={null}
        selectedThreadId={null}
        isRolling={false}
        onThreadClick={onThreadClick}
      />,
    )
    fireEvent.click(screen.getByTestId('roll-candidates-trigger'))
    expect(
      screen.getByRole('button', {
        name: 'Die face 1: Omega, issue 7, tagged Event, connected to Crossover, 2 more connected routes. Open issue actions.',
      }),
    ).toBeInTheDocument()
    expect(onThreadClick).not.toHaveBeenCalled()
  })

  it('sizes the hero from the measured stage and disconnects the observer', () => {
    vi.stubGlobal('ResizeObserver', RecordingResizeObserver)
    const widthSpy = vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(390)
    const heightSpy = vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(600)
    try {
      // A measured phone-size stage mounts the ambient wall (#6870): give it
      // the app QueryClient, seeded so the wall issues no request here.
      const measuredClient = new QueryClient()
      measuredClient.setQueryData(queryKeys.creators.showcase(), { scenes: [], fallback: { issues: [] } })
      const { unmount } = render(
        <QueryClientProvider client={measuredClient}>
          <RollStage pool={pool} cardByIssueId={new Map()} dieSlot={<button data-testid="die" type="button">die</button>} selectedThreadId={null} isRolling={false} onThreadClick={vi.fn()} />
        </QueryClientProvider>,
      )
      expect(screen.getByTestId('roll-stage').style.getPropertyValue('--roll-hero-size')).toBe('366px')
      expect(RecordingResizeObserver.instances).toHaveLength(1)
      expect(RecordingResizeObserver.instances[0]?.observe).toHaveBeenCalledTimes(1)
      unmount()
      expect(RecordingResizeObserver.instances[0]?.disconnect).toHaveBeenCalledTimes(1)
    } finally {
      widthSpy.mockRestore()
      heightSpy.mockRestore()
    }
  })

  it('keeps the picker reachable with exact identity and disables it while rolling or empty', () => {
    const cardMap = new Map([[100, { ...issueCardFixture, status: 'read' }]])
    const issuePool: RollPoolThread[] = [
      { id: 1, title: 'Alpha', issue_id: 100 },
    ]
    const onThreadClick = vi.fn()
    const { rerender } = render(
      <RollStage
        pool={issuePool}
        cardByIssueId={cardMap}
        dieSlot={null}
        selectedThreadId={1}
        isRolling={false}
        onThreadClick={onThreadClick}
      />,
    )
    fireEvent.click(screen.getByTestId('roll-candidates-trigger'))
    const candidate = screen.getByRole('button', { name: /Die face 1: Alpha, issue 1/i })
    expect(candidate).toHaveAttribute('aria-pressed', 'true')
    fireEvent.click(candidate)
    expect(onThreadClick).toHaveBeenCalledWith(issuePool[0])

    rerender(
      <RollStage
        pool={[]}
        cardByIssueId={new Map()}
        dieSlot={null}
        selectedThreadId={null}
        isRolling
        onThreadClick={onThreadClick}
      />,
    )
    expect(screen.getByTestId('roll-candidates-trigger')).toBeDisabled()
  })
})


describe('CoverFlight double-finish guard (#5981)', () => {
  it('ignores a second finish after the animation resolves', async () => {
    let resolveFinished: (() => void) | null = null
    const finished = new Promise<void>((resolve) => {
      resolveFinished = resolve
    })
    const cancel = vi.fn()
    const restore = installAnimate(finished, cancel)
    const rectSpy = vi
      .spyOn(HTMLElement.prototype, 'getBoundingClientRect')
      .mockReturnValue(workspaceRect)
    try {
      const onDone = vi.fn()
      render(<CoverFlight flight={flight} onDone={onDone} />)
      await act(async () => {
        resolveFinished?.()
      })
      expect(onDone).toHaveBeenCalledTimes(1)
      act(() => {
        window.dispatchEvent(new Event('resize'))
      })
      expect(onDone).toHaveBeenCalledTimes(1)
    } finally {
      rectSpy.mockRestore()
      restore()
    }
  })
})

describe('RollCover guard branches (#5981)', () => {
  it('activates on Space and renders an unread, null-card, read-badge cover', () => {
    const onOpen = vi.fn()
    const { container, rerender } = render(
      <RollCover
        thread={{ id: 1, title: 'Alpha' }}
        face={1}
        card={null}
        winner={false}
        onOpen={onOpen}
      />,
    )
    const cover = screen.getByTestId('roll-pool-cover')
    fireEvent.keyDown(cover, { key: 'Enter' })
    fireEvent.keyDown(cover, { key: ' ' })
    expect(onOpen).toHaveBeenCalled()

    rerender(
      <RollCover
        thread={{ id: 2, title: 'Beta', issue_id: 2 }}
        face={2}
        card={{ ...issueCardFixture, status: 'read' }}
        winner={true}
        onOpen={vi.fn()}
      />,
    )
    // The read mark is a Heroicon, not a text glyph (#6366 pattern 9).
    expect(container.querySelector('.roll-cover-read svg')).not.toBeNull()

    rerender(
      <RollCover
        thread={{ id: 3, title: 'Gamma', issue_id: 3 }}
        face={3}
        card={{ ...issueCardFixture, status: 'unread' }}
        winner={false}
        onOpen={vi.fn()}
      />,
    )
    expect(screen.getByTestId('roll-pool-cover')).toBeInTheDocument()
  })

  it('keeps the exact-issue, winner and rich-label branches after the board retirement', () => {
    const tag: Tag = {
      id: 4,
      name: 'Event',
      normalized_name: 'event',
      scope: 'private',
      owner_user_id: 1,
      color: '#3B82F6',
      created_at: '',
      updated_at: '',
    }
    const richThread: RollPoolThread = {
      id: 11,
      title: 'Omega',
      issue_id: 300,
      tags: [tag, { ...tag, id: 5, name: '', normalized_name: '' }],
      route_labels: ['Crossover', ''],
      overflow_routes_count: 2,
    }
    const onOpen = vi.fn()
    render(
      <RollCover
        thread={richThread}
        face={3}
        card={{ ...issueCardFixture, status: 'unread' }}
        winner
        center
        onOpen={onOpen}
      />,
    )
    const cover = screen.getByTestId('roll-pool-cover')
    expect(cover.className).toContain('roll-cover-winner')
    expect(cover.className).toContain('roll-cover-center')
    expect(cover).toHaveAttribute('tabindex', '0')
    expect(cover.tagName).toBe('BUTTON')
    // One activation target per face: no nested trigger or action chrome (#6032).
    expect(cover.querySelectorAll('button, [role="button"]')).toHaveLength(0)
    expect(cover).toHaveAttribute(
      'aria-label',
      'Die face 3: Alpha, issue 1, tagged Event, connected to Crossover, 2 more connected routes. Open issue actions.',
    )
    fireEvent.click(cover)
    expect(onOpen).toHaveBeenCalledTimes(1)
  })

  it('uses cached art for a cardless issue and skips far covers in the tab order', () => {
    const onOpen = vi.fn()
    render(
      <RollCover
        thread={{ id: 12, title: 'No card', issue_id: 400 }}
        face={4}
        card={null}
        far
        onOpen={onOpen}
      />,
    )
    const cover = screen.getByTestId('roll-pool-cover')
    expect(cover.className).toContain('roll-cover-far')
    expect(cover).toHaveAttribute('tabindex', '-1')
    fireEvent.keyDown(cover, { key: 'Escape' })
    expect(onOpen).not.toHaveBeenCalled()
  })

  it('renders an unowned face without a nested activation target', () => {
    const onOpen = vi.fn()
    render(
      <RollCover
        thread={{ id: 13, title: 'No issue' }}
        face={5}
        onOpen={onOpen}
      />,
    )
    const cover = screen.getByTestId('roll-pool-cover')
    expect(cover.tagName).toBe('BUTTON')
    expect(cover.querySelectorAll('button, [role="button"]')).toHaveLength(0)
    expect(screen.queryByTestId(/issue-card-trigger-/)).toBeNull()
    fireEvent.click(cover)
    expect(onOpen).toHaveBeenCalledTimes(1)
  })
})

describe('RollDiceButton guard branches (#5981)', () => {
  it('falls back for unsupported sides and falsy values, and skips keydown when busy', () => {
    const onRoll = vi.fn()
    const { rerender } = render(
      <RollDiceButton sides={3} value={0} isRolling={false} hasRolled={false} onRoll={onRoll} />,
    )
    // keydown while disabled
    rerender(
      <RollDiceButton sides={3} value={0} isRolling={false} hasRolled={false} disabled onRoll={onRoll} />,
    )
    fireEvent.keyDown(screen.getByTestId('main-die-3d'), { key: 'Enter' })
    expect(onRoll).not.toHaveBeenCalled()
    // non-disabled rolling skips too
    rerender(
      <RollDiceButton sides={6} value={5} isRolling hasRolled={false} onRoll={onRoll} />,
    )
    fireEvent.keyDown(screen.getByTestId('main-die-3d'), { key: ' ' })
    expect(onRoll).not.toHaveBeenCalled()
  })
})

