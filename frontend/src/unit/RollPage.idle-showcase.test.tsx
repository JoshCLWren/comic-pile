/**
 * Issue #6515: creator cover showcase in the idle Roll workspace.
 *
 * The wall reuses the shared gallery slideshow: two tight 2×2 banks from one
 * creator beside a fixed die, exact-issue accessible labels, explicit pause
 * that survives a Roll round trip, manual start under reduced motion, and no
 * showcase read when the measured stage cannot show the wall.
 */
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AmbientCoverGallery } from '../components/AmbientCoverGallery'
import { RollStage } from '../pages/RollPage/components/RollStage'
import { queryKeys } from '../query/queryKeys'
import api from '../services/api'
import type { CreatorShowcaseResponse } from '../services/api-creators'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const SHOWCASE = 'GET /api/v2/creators/showcase'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let queryClient: QueryClient

/** The showcase query as the real hook registered it, if it was used at all. */
function showcaseQuery() {
  return queryClient.getQueryCache().find({ queryKey: queryKeys.creators.showcase() })
}

function showcaseReads() {
  return ledger.requests().filter((request) => `${request.method} ${request.path}` === SHOWCASE)
}

function QueryWrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={queryClient}>{children}</QueryClientProvider>
}

class FakeMediaQueryList extends EventTarget implements MediaQueryList {
  onchange: MediaQueryList['onchange'] = null
  constructor(
    public matches: boolean,
    readonly media: string,
  ) {
    super()
  }
  addListener(): void {}
  removeListener(): void {}
}

function mockMatchMedia(matches: (query: string) => boolean) {
  vi.stubGlobal(
    'matchMedia',
    vi.fn((query: string) => new FakeMediaQueryList(matches(query), query)),
  )
}

const COVERAGE = {
  rated_issues_total: 12,
  rated_issues_with_creator_metadata: 12,
  ratings_complete: true,
  read_unrated_issues_total: 0,
  read_unrated_issues_with_creator_metadata: 0,
  read_unrated_complete: true,
  unread_issues_total: 0,
  unread_issues_with_creator_metadata: 0,
  upcoming_complete: true,
}

function cover(issueId: number): string {
  return `data:image/svg+xml;utf8,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#445566"/><text x="20" y="160" fill="white" font-size="24">${issueId}</text></svg>`,
  )}`
}

function sceneIssue(issueId: number, title: string, rating: number | null) {
  return {
    issue_id: issueId,
    issue_number: String(issueId % 100),
    thread_id: Math.floor(issueId / 100),
    thread_title: title,
    effective_rating: rating,
    cover_url: cover(issueId),
  }
}

const SCENE_A = {
  canonical_creator_key: 'creator:1',
  display_name: 'Grant Morrison',
  average_rating: 8.4,
  ratings_count: 12,
  coverage: COVERAGE,
  issues: Array.from({ length: 8 }, (_, index) => sceneIssue(101 + index, 'Batman', 9 - index * 0.2)),
}

const SCENE_B = {
  canonical_creator_key: 'creator:2',
  display_name: 'Jeff Lemire',
  average_rating: 7.1,
  ratings_count: 20,
  coverage: COVERAGE,
  issues: Array.from({ length: 8 }, (_, index) => sceneIssue(201 + index, 'Animal Man', 7.5 - index * 0.1)),
}

function makeShowcase(scenes = [SCENE_A, SCENE_B]): CreatorShowcaseResponse {
  return { scenes, fallback: { issues: [] } }
}

function renderGallery(props: Partial<Parameters<typeof AmbientCoverGallery>[0]> = {}) {
  return render(
    <MemoryRouter>
      <AmbientCoverGallery variant="wall" showcase={makeShowcase()} {...props} />
    </MemoryRouter>,
  )
}

const pool = [{ id: 1, title: 'Alpha', issue_id: 100 }]

function renderWithClient(ui: ReactNode) {
  return render(ui, { wrapper: QueryWrapper })
}

function renderStage(props: Partial<Parameters<typeof RollStage>[0]> = {}) {
  return renderWithClient(
    <MemoryRouter>
      <RollStage
        pool={pool}
        cardByIssueId={new Map()}
        dieSlot={
          <button type="button" data-testid="measured-die">
            die
          </button>
        }
        selectedThreadId={null}
        isRolling={false}
        onThreadClick={vi.fn()}
        {...props}
      />
    </MemoryRouter>,
  )
}

function tileIds(): number[] {
  return Array.from(document.querySelectorAll('[data-showcase-issue-id]')).map((element) =>
    Number(element.getAttribute('data-showcase-issue-id')),
  )
}

describe('Roll idle creator showcase (#6515)', () => {
  let stageWidth = 1200
  let stageHeight = 700

  beforeEach(() => {
    queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    // The idle Roll visit already holds the session's showcase read.
    queryClient.setQueryData(queryKeys.creators.showcase(), makeShowcase())
    ledger = installNetworkLedger(api, {
      handlers: { [SHOWCASE]: () => ({ data: makeShowcase() }) },
    })
    stageWidth = 1200
    stageHeight = 700
    vi.spyOn(Element.prototype, 'clientWidth', 'get').mockImplementation(() => stageWidth)
    vi.spyOn(Element.prototype, 'clientHeight', 'get').mockImplementation(() => stageHeight)
    mockMatchMedia((query) => query === '(min-width: 768px)')
  })

  afterEach(() => {
    expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
    queryClient.clear()
    vi.useRealTimers()
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  it('renders two tight 2×2 banks of one creator with exact distinct covers', () => {
    renderGallery()

    const left = screen.getByTestId('creator-showcase-bank-left')
    const right = screen.getByTestId('creator-showcase-bank-right')
    expect(left.querySelectorAll('[data-showcase-issue-id]')).toHaveLength(4)
    expect(right.querySelectorAll('[data-showcase-issue-id]')).toHaveLength(4)
    expect(new Set(tileIds()).size).toBe(8)
    expect(tileIds()).toEqual(SCENE_A.issues.map((issue) => issue.issue_id))

    // One creator, with its full-population average and rated count.
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.getByText(/Avg 8.4/)).toBeInTheDocument()
    expect(screen.getByText(/12 rated/)).toBeInTheDocument()

    // The artwork is inert; exact issue labels and scores stay accessible.
    expect(left).toHaveAttribute('aria-hidden', 'true')
    expect(right).toHaveAttribute('aria-hidden', 'true')
    expect(left.querySelectorAll('a,button,[tabindex]')).toHaveLength(0)
    expect(right.querySelectorAll('a,button,[tabindex]')).toHaveLength(0)
    const exact = screen.getByTestId('creator-showcase-issue-list')
    expect(exact.querySelectorAll('li')).toHaveLength(8)
    expect(exact).toHaveTextContent('Batman #1, rated 9.0')
    expect(exact).toHaveTextContent('Batman #8, rated 7.6')
  })

  it('swaps the complete scene on Next while the die stays fixed', () => {
    renderStage()
    const die = screen.getByTestId('measured-die')
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Next creator' }))

    expect(screen.getByRole('link', { name: 'Jeff Lemire' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Grant Morrison' })).not.toBeInTheDocument()
    expect(screen.getByText(/Avg 7.1/)).toBeInTheDocument()
    expect(screen.getByText(/20 rated/)).toBeInTheDocument()
    expect(tileIds()).toEqual(SCENE_B.issues.map((issue) => issue.issue_id))
    expect(screen.getByTestId('creator-showcase-issue-list')).toHaveTextContent('Animal Man #1, rated 7.5')
    expect(screen.getByTestId('measured-die')).toBe(die)

    // Previous returns the complete first scene, still around the same die.
    fireEvent.click(screen.getByRole('button', { name: 'Previous creator' }))

    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Jeff Lemire' })).not.toBeInTheDocument()
    expect(screen.getByText(/Avg 8.4/)).toBeInTheDocument()
    expect(screen.getByText(/12 rated/)).toBeInTheDocument()
    expect(tileIds()).toEqual(SCENE_A.issues.map((issue) => issue.issue_id))
    const issueList = screen.getByTestId('creator-showcase-issue-list')
    expect(issueList).toHaveTextContent('Batman #1, rated 9.0')
    expect(issueList).not.toHaveTextContent('Animal Man')
    expect(screen.getByTestId('measured-die')).toBe(die)
  })

  it('advances the scene on the shared timer', () => {
    vi.useFakeTimers()
    renderGallery()
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()

    act(() => { vi.advanceTimersByTime(13000) })

    expect(screen.getByRole('link', { name: 'Jeff Lemire' })).toBeInTheDocument()
    expect(screen.getByText(/Avg 7.1/)).toBeInTheDocument()
    expect(tileIds()).toEqual(SCENE_B.issues.map((issue) => issue.issue_id))
  })

  it('leaves the wall visible after explicit Pause but stops rotation, including across a Roll round trip', () => {
    vi.useFakeTimers()
    const { rerender } = renderGallery()
    const wall = () => screen.getByTestId('creator-showcase-wall')

    fireEvent.click(screen.getByRole('button', { name: 'Pause slideshow' }))
    act(() => { vi.advanceTimersByTime(26000) })
    expect(wall()).toBeVisible()
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()

    // Roll initiation hides the wall but keeps the controller mounted.
    rerender(
      <MemoryRouter>
        <AmbientCoverGallery variant="wall" showcase={makeShowcase()} suspended />
      </MemoryRouter>,
    )
    act(() => { vi.advanceTimersByTime(26000) })
    expect(screen.getByTestId('creator-showcase-wall')).toHaveClass('roll-showcase')

    // Returning to idle honors the explicit pause instead of auto-resuming.
    rerender(
      <MemoryRouter>
        <AmbientCoverGallery variant="wall" showcase={makeShowcase()} suspended={false} />
      </MemoryRouter>,
    )
    act(() => { vi.advanceTimersByTime(26000) })
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Play slideshow' })).toBeInTheDocument()
  })

  it('starts manual under reduced motion', () => {
    vi.useFakeTimers()
    mockMatchMedia((query) => query === '(prefers-reduced-motion: reduce)')
    renderGallery()

    expect(screen.getByRole('button', { name: 'Play slideshow' })).toBeInTheDocument()
    act(() => { vi.advanceTimersByTime(26000) })
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
  })

  it('omits a failed cover without repeating art or borrowing another creator', () => {
    renderGallery()
    const images = Array.from(document.querySelectorAll('[data-showcase-issue-id] img'))
    expect(images).toHaveLength(8)

    fireEvent.error(images[0]!)

    const ids = tileIds()
    expect(ids).toHaveLength(7)
    expect(new Set(ids).size).toBe(7)
    // Only the broken cover is omitted, in rank order, with nothing borrowed
    // from the other creator's scene.
    expect(ids).toEqual(SCENE_A.issues.slice(1).map((issue) => issue.issue_id))
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.getByTestId('creator-showcase-issue-list')).not.toHaveTextContent('Animal Man')
  })

  it('keeps the wall visible but suspended through a roll (#6936)', () => {
    vi.useFakeTimers()
    const { rerender } = renderStage()
    const wall = () => screen.getByTestId('creator-showcase-wall')
    expect(wall()).not.toHaveClass('hidden')
    expect(showcaseQuery()?.isDisabled()).toBe(false)

    // Rolling never blanks the stage: the wall stays painted around the die
    // while its rotation is suspended, so the scene cannot advance mid-roll.
    rerender(
      <MemoryRouter>
        <RollStage
          pool={pool}
          cardByIssueId={new Map()}
          dieSlot={<button type="button" data-testid="measured-die">die</button>}
          selectedThreadId={null}
          isRolling
          onThreadClick={vi.fn()}
        />
      </MemoryRouter>,
    )
    expect(wall()).not.toHaveClass('hidden')
    expect(screen.getByTestId('measured-die')).toBeInTheDocument()
    act(() => { vi.advanceTimersByTime(26000) })
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.queryByRole('link', { name: 'Jeff Lemire' })).not.toBeInTheDocument()

    // Back to idle, the suspended rotation resumes from the same scene.
    rerender(
      <MemoryRouter>
        <RollStage
          pool={pool}
          cardByIssueId={new Map()}
          dieSlot={<button type="button" data-testid="measured-die">die</button>}
          selectedThreadId={null}
          isRolling={false}
          onThreadClick={vi.fn()}
        />
      </MemoryRouter>,
    )
    act(() => { vi.advanceTimersByTime(13000) })
    expect(screen.getByRole('link', { name: 'Jeff Lemire' })).toBeInTheDocument()
  })

  it('keeps an explicit pause across a roll and hides the wall only in the rating workspace', () => {
    vi.useFakeTimers()
    const { rerender } = renderStage()
    const wall = () => screen.getByTestId('creator-showcase-wall')

    fireEvent.click(screen.getByRole('button', { name: 'Pause slideshow' }))

    // An explicit pause is honored while rolling, and the wall stays visible.
    rerender(
      <MemoryRouter>
        <RollStage
          pool={pool}
          cardByIssueId={new Map()}
          dieSlot={<button type="button" data-testid="measured-die">die</button>}
          selectedThreadId={null}
          isRolling
          onThreadClick={vi.fn()}
        />
      </MemoryRouter>,
    )
    expect(wall()).not.toHaveClass('hidden')
    act(() => { vi.advanceTimersByTime(26000) })
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()

    // The rating composition owns the workspace, so only it takes the wall
    // out of sight.
    rerender(
      <MemoryRouter>
        <RollStage
          pool={pool}
          cardByIssueId={new Map()}
          dieSlot={<button type="button" data-testid="measured-die">die</button>}
          selectedThreadId={null}
          isRolling={false}
          isRatingView
          onThreadClick={vi.fn()}
        />
      </MemoryRouter>,
    )
    expect(wall()).toHaveClass('hidden')

    // Returning to idle honors the explicit pause instead of auto-resuming.
    rerender(
      <MemoryRouter>
        <RollStage
          pool={pool}
          cardByIssueId={new Map()}
          dieSlot={<button type="button" data-testid="measured-die">die</button>}
          selectedThreadId={null}
          isRolling={false}
          onThreadClick={vi.fn()}
        />
      </MemoryRouter>,
    )
    act(() => { vi.advanceTimersByTime(26000) })
    expect(wall()).not.toHaveClass('hidden')
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Play slideshow' })).toBeInTheDocument()
  })

  it('does not mount or read the showcase on mobile or without measured spare space', () => {
    queryClient.clear()
    mockMatchMedia(() => false)
    const { unmount } = renderStage()
    expect(screen.queryByTestId('creator-showcase-wall')).toBeNull()
    unmount()

    mockMatchMedia((query) => query === '(min-width: 768px)')
    stageWidth = 900
    renderStage()
    expect(screen.queryByTestId('creator-showcase-wall')).toBeNull()
    expect(showcaseQuery()?.isDisabled()).toBe(true)
    expect(showcaseReads()).toEqual([])
    expect(tileIds()).toEqual([])
  })

  it('issues one bounded showcase read when the desktop stage has spare space', async () => {
    queryClient.clear()
    renderStage()
    await waitFor(() => expect(showcaseReads()).toHaveLength(1))
    expect(await screen.findByTestId('creator-showcase-wall')).toBeInTheDocument()
  })
})
