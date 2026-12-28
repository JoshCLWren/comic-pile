import { act, fireEvent, render, screen } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AmbientCoverGallery } from '../components/AmbientCoverGallery'
import { RollStage } from '../pages/RollPage/components/RollStage'
import { queryKeys } from '../query/queryKeys'
import { AmbientWallProvider } from '../contexts/AmbientWallContext'
import api from '../services/api'
import type {
  CreatorShowcaseIssue,
  CreatorShowcaseResponse,
  CreatorShowcaseScene,
} from '../services/api-creators'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'

const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let queryClient: QueryClient

/** The shell reads the reader's own covers once; none of them is a creator's. */
const DEFAULT_COVERS = [9001, 9002, 9003, 9004, 9005, 9006].map((id) => ({
  issue_id: id,
  image_url: `https://default.example.test/covers/${id}.jpg`,
}))

const SHELL_POOL = {
  'GET /api/v2/ambientCovers': () => ({ data: { items: DEFAULT_COVERS, next_page_token: null } }),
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

function cover(id: number): string {
  return `https://comicvine.gamespot.com/a/uploads/original/1/${id}.jpg`
}

function sceneIssue(id: number, title: string): CreatorShowcaseIssue {
  return {
    issue_id: id,
    issue_number: String(id % 100),
    thread_id: Math.floor(id / 100),
    thread_title: title,
    effective_rating: 4,
    cover_url: cover(id),
  }
}

function makeScene(key: string, name: string, count: number, base: number): CreatorShowcaseScene {
  return {
    canonical_creator_key: key,
    display_name: name,
    average_rating: 4.5,
    ratings_count: count,
    credited_roles: ['writer'],
    coverage: COVERAGE,
    issues: Array.from({ length: count }, (_, index) =>
      sceneIssue(base + index, `${name} Series`),
    ),
  }
}

function makeShowcase(scenes: CreatorShowcaseScene[]): CreatorShowcaseResponse {
  return { scenes, fallback: { issues: [] }, seed: 1, next_page_token: null }
}

/** The signed-in shell, which owns the wall the showcase supplies with art. */
function QueryWrapper({ children, ownerId = 7 }: { children: ReactNode; ownerId?: number }) {
  return (
    <QueryClientProvider client={queryClient}>
      <AmbientWallProvider ownerId={ownerId}>{children}</AmbientWallProvider>
    </QueryClientProvider>
  )
}

function renderWall(
  showcase: CreatorShowcaseResponse | null,
  props: Partial<Parameters<typeof AmbientCoverGallery>[0]> = {},
) {
  return render(
    <QueryWrapper>
      <MemoryRouter>
        <AmbientCoverGallery variant="wall" showcase={showcase} ownerId={7} {...props} />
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

function setVisibility(state: DocumentVisibilityState) {
  Object.defineProperty(document, 'visibilityState', { value: state, configurable: true })
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'))
  })
}

const SCENE_A = makeScene('creator:a', 'Creator A', 6, 100)
const SCENE_B = makeScene('creator:b', 'Creator B', 6, 200)
const SCENE_C = makeScene('creator:c', 'Creator C', 6, 300)

describe('CreatorShowcaseWall interactions (#7225)', () => {
  beforeEach(() => {
    queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    ledger = installNetworkLedger(api, { handlers: SHELL_POOL })
    mockMatchMedia((query) => query === '(min-width: 768px)')
    setVisibility('visible')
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
    setVisibility('visible')
  })

  it('advances 15 seconds after the visible scene commits, not before', async () => {
    vi.useFakeTimers()
    renderWall(makeShowcase([SCENE_A, SCENE_B]))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()

    act(() => {
      vi.advanceTimersByTime(14999)
    })
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    act(() => {
      vi.advanceTimersByTime(1)
    })
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument()
  })

  it('supports rapid browsing and wraps the pool', async () => {
    // #7536: the Ready wireframe keeps prev/pause/next off screen. The single
    // allowed "Browse creators" control advances the slideshow; the pause
    // semantics it used to expose live in useShowcaseSlideshow.test.tsx.
    vi.useFakeTimers()
    renderWall(makeShowcase([SCENE_A, SCENE_B, SCENE_C]))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Browse creators' }))
    fireEvent.click(screen.getByRole('button', { name: 'Browse creators' }))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator C' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Browse creators' }))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
  })

  it('pauses on hover and focus and resumes after leaving', async () => {
    vi.useFakeTimers()
    renderWall(makeShowcase([SCENE_A, SCENE_B]))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    const wall = screen.getByTestId('creator-showcase-wall')

    fireEvent.mouseEnter(wall)
    act(() => {
      vi.advanceTimersByTime(30000)
    })
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    fireEvent.mouseLeave(wall)
    act(() => {
      vi.advanceTimersByTime(15000)
    })
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument()

    fireEvent.focus(screen.getByRole('button', { name: 'Browse creators' }))
    act(() => {
      vi.advanceTimersByTime(30000)
    })
    expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument()
    fireEvent.blur(screen.getByRole('button', { name: 'Browse creators' }))
  })

  it('uses immediate atomic swaps under reduced motion and still allows manual navigation', async () => {
    vi.useFakeTimers()
    mockMatchMedia((query) => query === '(prefers-reduced-motion: reduce)')
    renderWall(makeShowcase([SCENE_A, SCENE_B]))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    expect(screen.getByTestId('ambient-cover-canvas')).not.toHaveClass('creator-exhibit-enter')

    act(() => {
      vi.advanceTimersByTime(30000)
    })
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    fireEvent.click(screen.getByRole('button', { name: 'Browse creators' }))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument()
    expect(screen.getByTestId('ambient-cover-canvas')).not.toHaveClass('creator-exhibit-enter')
  })

  it('keeps the held wall through a roll and pauses while hidden or suspended', async () => {
    vi.useFakeTimers()
    vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(1200)
    vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(700)
    queryClient.setQueryData(queryKeys.creators.showcase(), makeShowcase([SCENE_A, SCENE_B]))
    const pool = [{ id: 1, title: 'Alpha', issue_id: 100 }]
    const dieSlot = (
      <button type="button" data-testid="measured-die">
        die
      </button>
    )
    const { rerender } = render(
      <QueryWrapper>
        <MemoryRouter>
          <RollStage
            pool={pool}
            cardByIssueId={new Map()}
            dieSlot={dieSlot}
            selectedThreadId={null}
            isRolling={false}
            ownerId={7}
            onThreadClick={vi.fn()}
          />
        </MemoryRouter>
      </QueryWrapper>,
    )
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()

    act(() => {
      vi.advanceTimersByTime(15000)
    })
    const pending = screen.getByTestId('creator-exhibit-staging')

    rerender(
      <QueryWrapper>
        <MemoryRouter>
          <RollStage
            pool={pool}
            cardByIssueId={new Map()}
            dieSlot={dieSlot}
            selectedThreadId={null}
            isRolling
            ownerId={7}
            onThreadClick={vi.fn()}
          />
        </MemoryRouter>
      </QueryWrapper>,
    )
    expect(pending).not.toBeInTheDocument()
    await loadImages(pending)
    expect(screen.queryByTestId('creator-exhibit-staging')).toBeNull()
    expect(screen.getByTestId('creator-showcase-wall')).not.toHaveClass('hidden')
    act(() => {
      vi.advanceTimersByTime(30000)
    })
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()

    setVisibility('hidden')
    act(() => {
      vi.advanceTimersByTime(30000)
    })
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    setVisibility('visible')

    rerender(
      <QueryWrapper>
        <MemoryRouter>
          <RollStage
            pool={pool}
            cardByIssueId={new Map()}
            dieSlot={dieSlot}
            selectedThreadId={null}
            isRolling={false}
            ownerId={7}
            onThreadClick={vi.fn()}
          />
        </MemoryRouter>
      </QueryWrapper>,
    )
    act(() => {
      vi.advanceTimersByTime(15000)
    })
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument()
  })

  it('keeps staging a browsed creator when one cover fails and six remain', async () => {
    const sceneB = makeScene('creator:b', 'Creator B', 7, 200)
    renderWall(makeShowcase([SCENE_A, sceneB]))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Browse creators' }))
    const failed = screen.getByTestId('creator-exhibit-staging').querySelector('img')
    expect(failed).not.toBeNull()
    fireEvent.error(failed!)

    // Creator B lost one cover but still has six usable covers, so the browse
    // stays staged and commits from the remaining covers.
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: 'Creator A' })).toBeNull()
  })

  it('resets the wall and staged art on account switch', async () => {
    const { rerender } = renderWall(makeShowcase([SCENE_A]))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()

    rerender(
      <QueryWrapper ownerId={8}>
        <MemoryRouter>
          <AmbientCoverGallery
            variant="wall"
            showcase={makeShowcase([SCENE_B])}
            ownerId={8}
          />
        </MemoryRouter>
      </QueryWrapper>,
    )
    expect(screen.queryByRole('group', { name: 'Creator A' })).toBeNull()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument()
  })

  it('shows the ordinary backdrop with no caption when no creator qualifies', async () => {
    renderWall(makeShowcase([]))
    expect(screen.getByTestId('creator-showcase-wall')).toBeInTheDocument()
    expect(screen.queryByTestId('creator-showcase-meta')).toBeNull()
    expect(screen.queryByRole('group')).toBeNull()
    expect(screen.queryByTestId('ambient-cover-tile')).toBeNull()
    expect(screen.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'empty')
  })

  it('does not switch wall source while suspended', async () => {
    const { rerender } = renderWall(makeShowcase([SCENE_A, SCENE_B]))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()

    rerender(
      <QueryWrapper>
        <MemoryRouter>
          <AmbientCoverGallery variant="wall" showcase={makeShowcase([SCENE_A, SCENE_B])} ownerId={7} suspended />
        </MemoryRouter>
      </QueryWrapper>,
    )

    const toggle = screen.getByRole('button', { name: 'Show my covers' })
    expect(toggle).toBeDisabled()
    fireEvent.click(toggle)
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    expect(toggle).toHaveAttribute('aria-pressed', 'false')
  })

  it('lets the reader return to their own covers and back to creator art', async () => {
    renderWall(makeShowcase([SCENE_A, SCENE_B]))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()

    fireEvent.click(screen.getByRole('button', { name: 'Show my covers' }))
    expect(screen.queryByRole('group', { name: 'Creator A' })).toBeNull()
    expect(screen.queryByTestId('creator-showcase-meta')).toBeNull()
    const toggle = screen.getByRole('button', { name: 'Show my covers' })
    expect(toggle).toHaveAttribute('aria-pressed', 'true')
    await loadImages()
    const defaultUrls = Array.from(
      document.querySelectorAll('[data-testid="ambient-cover-tile"] img'),
    ).map((img) => img.getAttribute('src') ?? '')
    expect(defaultUrls.length).toBeGreaterThan(0)
    expect(defaultUrls.every((src) => src.includes('default.example.test/covers/'))).toBe(true)
    expect(defaultUrls.some((src) => src.includes('comicvine.gamespot.com'))).toBe(false)

    fireEvent.click(toggle)
    // While the creator art is being restored, keep the reader's covers visible.
    expect(screen.queryByRole('group', { name: 'Creator A' })).toBeNull()
    expect(toggle).toHaveAttribute('aria-pressed', 'true')
    expect(
      Array.from(document.querySelectorAll('[data-testid="ambient-cover-tile"] img')).every(
        (img) => (img.getAttribute('src') ?? '').includes('default.example.test/covers/'),
      ),
    ).toBe(true)
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Show my covers' })).toHaveAttribute('aria-pressed', 'false')
    const creatorUrls = Array.from(
      document.querySelectorAll('[data-testid="ambient-cover-tile"] img'),
    ).map((img) => img.getAttribute('src') ?? '')
    expect(creatorUrls.length).toBeGreaterThan(0)
    expect(creatorUrls.every((src) => src.includes('comicvine.gamespot.com'))).toBe(true)
    expect(creatorUrls.some((src) => src.includes('default.example.test/covers/'))).toBe(false)
  })
})
