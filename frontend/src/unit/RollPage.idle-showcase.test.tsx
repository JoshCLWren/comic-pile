/**
 * Issues #6515/#6870/#7225: creator cover showcase in the idle Roll workspace.
 *
 * The creator's covers replace the reader's pool on the shell's one wall
 * (#8014), with the compact creator caption and controls in the stage's
 * foreground band. The held art stays through a roll, and the showcase mounts
 * only when the measured stage has space.
 */
import { act, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { RollStage } from '../pages/RollPage/components/RollStage'
import { queryKeys } from '../query/queryKeys'
import { AmbientWallProvider } from '../contexts/AmbientWallContext'
import api from '../services/api'
import type { CreatorShowcaseResponse } from '../services/api-creators'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const SHOWCASE = 'GET /api/v2/creators/showcase'
const AMBIENT_POOL = 'GET /api/v2/ambientCovers'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let queryClient: QueryClient

function showcaseQuery() {
  return queryClient.getQueryCache().find({ queryKey: queryKeys.creators.showcase() })
}

function showcaseReads() {
  return ledger.requests().filter((request) => `${request.method} ${request.path}` === SHOWCASE)
}

/** The signed-in shell, which owns the wall the showcase supplies with art. */
function QueryWrapper({ children, ownerId = 1 }: { children: ReactNode; ownerId?: number }) {
  return (
    <QueryClientProvider client={queryClient}>
      <AmbientWallProvider ownerId={ownerId}>{children}</AmbientWallProvider>
    </QueryClientProvider>
  )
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
  return `https://comicvine.gamespot.com/a/uploads/original/1/${issueId}.jpg`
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

function makeScene(key: string, name: string, base: number, count = 6) {
  return {
    canonical_creator_key: key,
    display_name: name,
    average_rating: 8.4,
    ratings_count: 12,
    credited_roles: ['writer'],
    coverage: COVERAGE,
    issues: Array.from({ length: count }, (_, index) =>
      sceneIssue(base + index, `${name} Series`, 9 - index * 0.2),
    ),
  }
}

const SCENE_A = makeScene('creator:1', 'Grant Morrison', 100)
const SCENE_B = makeScene('creator:2', 'Jeff Lemire', 200)

function makeShowcase(scenes = [SCENE_A, SCENE_B]): CreatorShowcaseResponse {
  return { scenes, fallback: { issues: [] }, seed: 1, next_page_token: null }
}

function renderStage(props: Partial<Parameters<typeof RollStage>[0]> = {}) {
  return render(
    <QueryWrapper>
      <MemoryRouter>
        <RollStage
          pool={[{ id: 1, title: 'Alpha', issue_id: 100 }]}
          cardByIssueId={new Map()}
          dieSlot={
            <button type="button" data-testid="measured-die">
              die
            </button>
          }
          selectedThreadId={null}
          isRolling={false}
          ownerId={1}
          onThreadClick={vi.fn()}
          {...props}
        />
      </MemoryRouter>
    </QueryWrapper>,
  )
}

async function loadImages(root: ParentNode = document) {
  for (const image of Array.from(root.querySelectorAll('img'))) {
    fireEvent.load(image)
  }
  await act(async () => {
    await Promise.resolve()
    await Promise.resolve()
  })
}

describe('Roll idle creator showcase (#6515/#6870/#7225)', () => {
  let stageWidth = 1200
  let stageHeight = 700

  beforeEach(() => {
    queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    queryClient.setQueryData(queryKeys.creators.showcase(), makeShowcase())
    ledger = installNetworkLedger(api, {
      handlers: {
        [SHOWCASE]: () => ({ data: makeShowcase() }),
        [AMBIENT_POOL]: () => ({ data: { items: [], next_page_token: null } }),
      },
    })
    stageWidth = 1200
    stageHeight = 700
    vi.spyOn(Element.prototype, 'clientWidth', 'get').mockImplementation(() => stageWidth)
    vi.spyOn(Element.prototype, 'clientHeight', 'get').mockImplementation(() => stageHeight)
    mockMatchMedia((query) => query === '(min-width: 768px)')
    class DeliveringResizeObserver implements ResizeObserver {
      constructor(private callback: ResizeObserverCallback) {}
      observe(): void {
        // SAFETY: the exhibit canvas reads only contentRect; this stub entry carries that field.
        const entries = [{ contentRect: { width: 1200, height: 700 } } as ResizeObserverEntry]
        this.callback(entries, this)
      }
      unobserve(): void {}
      disconnect(): void {}
    }
    vi.stubGlobal('ResizeObserver', DeliveringResizeObserver)
  })

  afterEach(() => {
    expect(ledger.unhandled().filter((request) => request !== 'GET /api/v2/auth/csrf')).toEqual([])
    api.defaults.adapter = originalAdapter
    queryClient.clear()
    vi.useRealTimers()
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
  })

  it('keeps the mosaic, shows the creator credit line, and keeps rating details for screen readers', async () => {
    renderStage()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))

    const wall = screen.getByTestId('creator-showcase-wall')
    expect(screen.queryByTestId('creator-showcase-bank-left')).toBeNull()
    expect(screen.queryByTestId('creator-showcase-bank-right')).toBeNull()
    expect(wall.querySelectorAll('[data-showcase-issue-id]')).toHaveLength(0)
    expect(screen.getByRole('group', { name: 'Grant Morrison' })).toBeInTheDocument()
    const meta = screen.getByTestId('creator-showcase-meta')
    expect(meta).not.toHaveClass('sr-only')
    expect(screen.queryByRole('link', { name: 'Grant Morrison' })).not.toBeInTheDocument()
    const credit = screen.getByTestId('creator-showcase-credit')
    expect(credit).not.toHaveClass('sr-only')
    expect(credit).toHaveTextContent('Grant Morrison · Writer')
    expect(meta).toHaveTextContent('Grant Morrison · Writer')
    expect(screen.getByText(/Avg 8.4\/5/)).toHaveClass('sr-only')
    expect(screen.getByText(/12 rated comics/)).toHaveClass('sr-only')
    expect(screen.getByText('Your ratings of these comics')).toHaveClass('sr-only')
    expect(screen.getByTestId('creator-showcase-issue-list')).toHaveTextContent('Grant Morrison Series #0, rated 9.0')
    // #7536: the Ready wireframe keeps prev/pause/next off screen; only the
    // single labelled browse control is allowed in their place.
    expect(screen.getByRole('button', { name: 'Browse the pool' })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Previous creator' })).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Next creator' })).not.toBeInTheDocument()
    expect(ledger.requests().filter((request) => `${request.method} ${request.path}` === AMBIENT_POOL).length)
      .toBeLessThanOrEqual(1)
  })

  it('swaps the complete scene on Browse while the die stays fixed', async () => {
    renderStage()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    const die = screen.getByTestId('measured-die')
    expect(screen.getByRole('group', { name: 'Grant Morrison' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Browse the pool' }))
    expect(screen.getByRole('group', { name: 'Grant Morrison' })).toBeInTheDocument()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))

    expect(screen.getByRole('group', { name: 'Jeff Lemire' })).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: 'Grant Morrison' })).not.toBeInTheDocument()
    expect(screen.getByText(/Avg 8.4\/5/)).toBeInTheDocument()
    expect(screen.getByTestId('creator-showcase-issue-list')).toHaveTextContent('Jeff Lemire Series #0, rated 9.0')
    expect(screen.getByTestId('measured-die')).toBe(die)

    // Two scenes: browsing again wraps back to the first.
    fireEvent.click(screen.getByRole('button', { name: 'Browse the pool' }))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: 'Jeff Lemire' })).not.toBeInTheDocument()
    expect(screen.getByTestId('measured-die')).toBe(die)
  })

  it('keeps the wall visible but suspended through a roll and hides it only in the rating workspace', async () => {
    vi.useFakeTimers()
    const { rerender } = renderStage()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    const wall = () => screen.getByTestId('creator-showcase-wall')
    expect(wall()).not.toHaveClass('hidden')
    expect(showcaseQuery()?.isDisabled()).toBe(false)

    rerender(
      <QueryWrapper>
        <MemoryRouter>
          <RollStage
            pool={[{ id: 1, title: 'Alpha', issue_id: 100 }]}
            cardByIssueId={new Map()}
            dieSlot={<button type="button" data-testid="measured-die">die</button>}
            selectedThreadId={null}
            isRolling
            ownerId={1}
            onThreadClick={vi.fn()}
          />
        </MemoryRouter>
      </QueryWrapper>,
    )
    expect(wall()).not.toHaveClass('hidden')
    act(() => {
      vi.advanceTimersByTime(30000)
    })
    expect(screen.getByRole('group', { name: 'Grant Morrison' })).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: 'Jeff Lemire' })).not.toBeInTheDocument()

    rerender(
      <QueryWrapper>
        <MemoryRouter>
          <RollStage
            pool={[{ id: 1, title: 'Alpha', issue_id: 100 }]}
            cardByIssueId={new Map()}
            dieSlot={<button type="button" data-testid="measured-die">die</button>}
            selectedThreadId={null}
            isRolling={false}
            isRatingView
            ownerId={1}
            onThreadClick={vi.fn()}
          />
        </MemoryRouter>
      </QueryWrapper>,
    )
    expect(wall()).toHaveClass('hidden')

    rerender(
      <QueryWrapper>
        <MemoryRouter>
          <RollStage
            pool={[{ id: 1, title: 'Alpha', issue_id: 100 }]}
            cardByIssueId={new Map()}
            dieSlot={<button type="button" data-testid="measured-die">die</button>}
            selectedThreadId={null}
            isRolling={false}
            ownerId={1}
            onThreadClick={vi.fn()}
          />
        </MemoryRouter>
      </QueryWrapper>,
    )
    act(() => {
      vi.advanceTimersByTime(15000)
    })
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Jeff Lemire' })).toBeInTheDocument()
  })

  it('mounts the wall at a measured phone size but does not mount or read without measured space', async () => {
    mockMatchMedia(() => false)
    stageWidth = 390
    stageHeight = 600
    const { unmount } = renderStage()
    expect(await screen.findByTestId('creator-showcase-wall')).toBeInTheDocument()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Grant Morrison' })).toBeInTheDocument()
    unmount()

    queryClient.clear()
    mockMatchMedia((query) => query === '(min-width: 768px)')
    stageWidth = 240
    stageHeight = 240
    renderStage()
    expect(screen.queryByTestId('creator-showcase-wall')).toBeNull()
    expect(showcaseQuery()).toBeUndefined()
    expect(showcaseReads()).toEqual([])
    expect(document.querySelectorAll('[data-testid="ambient-cover-tile"]')).toHaveLength(0)
  })

  it('issues one bounded showcase read when the desktop stage has spare space', async () => {
    queryClient.clear()
    renderStage()
    await waitFor(() => expect(showcaseReads()).toHaveLength(1))
    expect(await screen.findByTestId('creator-showcase-wall')).toBeInTheDocument()
  })
})
