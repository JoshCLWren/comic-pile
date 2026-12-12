/**
 * Issue #6515: creator cover showcase in the idle Roll workspace.
 *
 * The wall reuses the shared gallery slideshow: two tight 2×2 banks from one
 * creator beside a fixed die, exact-issue accessible labels, explicit pause
 * that survives a Roll round trip, manual start under reduced motion, and no
 * showcase read when the measured stage cannot show the wall.
 *
 * The showcase service is a real object with one spied method (no module
 * mocking): lifecycle tests seed the shared query cache so a scene renders
 * synchronously, while eligibility tests leave the cache empty and assert the
 * bounded HTTP read is issued only when the wall can actually render.
 */
import { act, fireEvent, render, screen, waitFor, type RenderResult } from '@testing-library/react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter } from 'react-router-dom'
import type { ReactElement } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from 'vitest'
import { AmbientCoverGallery } from '../components/AmbientCoverGallery'
import { RollStage } from '../pages/RollPage/components/RollStage'
import { queryKeys } from '../query/queryKeys'
import { creatorsApi, type CreatorShowcaseResponse } from '../services/api-creators'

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

interface QueryRender extends RenderResult {
  client: QueryClient
  rerenderWithQuery: (ui: ReactElement) => void
}

/**
 * Render inside one query client. Seeding the showcase key exercises the
 * presentation synchronously; an empty cache exercises the bounded read.
 */
function renderWithQuery(ui: ReactElement, { seedShowcase = true } = {}): QueryRender {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  if (seedShowcase) client.setQueryData(queryKeys.creators.showcase(), makeShowcase())
  const wrap = (node: ReactElement) => (
    <QueryClientProvider client={client}>
      <MemoryRouter>{node}</MemoryRouter>
    </QueryClientProvider>
  )
  const result = render(wrap(ui))
  return {
    ...result,
    client,
    rerenderWithQuery: (node: ReactElement) => result.rerender(wrap(node)),
  }
}

function renderGallery(
  props: Partial<Parameters<typeof AmbientCoverGallery>[0]> = {},
): QueryRender {
  return renderWithQuery(<AmbientCoverGallery variant="wall" showcase={makeShowcase()} {...props} />)
}

const pool = [{ id: 1, title: 'Alpha', issue_id: 100 }]

function renderStage(
  props: Partial<Parameters<typeof RollStage>[0]> = {},
  options: { seedShowcase?: boolean } = {},
): QueryRender {
  return renderWithQuery(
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
    />,
    options,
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
  let getShowcase: MockInstance<typeof creatorsApi.getShowcase>

  beforeEach(() => {
    stageWidth = 1200
    stageHeight = 700
    getShowcase = vi.spyOn(creatorsApi, 'getShowcase').mockResolvedValue(makeShowcase())
    vi.spyOn(Element.prototype, 'clientWidth', 'get').mockImplementation(() => stageWidth)
    vi.spyOn(Element.prototype, 'clientHeight', 'get').mockImplementation(() => stageHeight)
    mockMatchMedia((query) => query === '(min-width: 768px)')
  })

  afterEach(() => {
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
    const view = renderGallery()
    const wall = () => screen.getByTestId('creator-showcase-wall')

    fireEvent.click(screen.getByRole('button', { name: 'Pause slideshow' }))
    act(() => { vi.advanceTimersByTime(26000) })
    expect(wall()).toBeVisible()
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()

    // Roll initiation hides the wall but keeps the controller mounted.
    view.rerenderWithQuery(<AmbientCoverGallery variant="wall" showcase={makeShowcase()} suspended />)
    act(() => { vi.advanceTimersByTime(26000) })
    expect(screen.getByTestId('creator-showcase-wall')).toHaveClass('roll-showcase')

    // Returning to idle honors the explicit pause instead of auto-resuming.
    view.rerenderWithQuery(
      <AmbientCoverGallery variant="wall" showcase={makeShowcase()} suspended={false} />,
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
    expect(ids).not.toContain(SCENE_A.issues[0]?.issue_id)
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
  })

  it('hides and suspends the wall through rolling and rating while keeping the die', () => {
    vi.useFakeTimers()
    const view = renderStage()
    const wall = () => screen.getByTestId('creator-showcase-wall')
    expect(wall()).not.toHaveClass('hidden')

    // An explicit pause is honored while the wall is hidden and after return.
    fireEvent.click(screen.getByRole('button', { name: 'Pause slideshow' }))
    act(() => { vi.advanceTimersByTime(26000) })
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()

    view.rerenderWithQuery(
      <RollStage
        pool={pool}
        cardByIssueId={new Map()}
        dieSlot={<button type="button" data-testid="measured-die">die</button>}
        selectedThreadId={null}
        isRolling
        onThreadClick={vi.fn()}
      />,
    )
    expect(wall()).toHaveClass('hidden')
    expect(screen.getByTestId('measured-die')).toBeInTheDocument()
    act(() => { vi.advanceTimersByTime(26000) })

    view.rerenderWithQuery(
      <RollStage
        pool={pool}
        cardByIssueId={new Map()}
        dieSlot={<button type="button" data-testid="measured-die">die</button>}
        selectedThreadId={null}
        isRolling={false}
        isRatingView
        onThreadClick={vi.fn()}
      />,
    )
    expect(wall()).toHaveClass('hidden')

    view.rerenderWithQuery(
      <RollStage
        pool={pool}
        cardByIssueId={new Map()}
        dieSlot={<button type="button" data-testid="measured-die">die</button>}
        selectedThreadId={null}
        isRolling={false}
        onThreadClick={vi.fn()}
      />,
    )
    act(() => { vi.advanceTimersByTime(26000) })
    expect(wall()).not.toHaveClass('hidden')
    expect(screen.getByRole('link', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Play slideshow' })).toBeInTheDocument()
  })

  it('does not mount or read the showcase on mobile or without measured spare space', async () => {
    mockMatchMedia(() => false)
    const mobile = renderStage({}, { seedShowcase: false })
    expect(screen.queryByTestId('creator-showcase-wall')).toBeNull()
    mobile.unmount()

    mockMatchMedia((query) => query === '(min-width: 768px)')
    stageWidth = 900
    renderStage({}, { seedShowcase: false })
    expect(screen.queryByTestId('creator-showcase-wall')).toBeNull()
    expect(tileIds()).toEqual([])
    await waitFor(() => expect(getShowcase).not.toHaveBeenCalled())
  })

  it('issues one bounded showcase read when the desktop stage has spare space', async () => {
    renderStage({}, { seedShowcase: false })

    await waitFor(() => expect(getShowcase).toHaveBeenCalledTimes(1))
    expect(await screen.findByTestId('creator-showcase-wall')).toBeInTheDocument()
  })
})
