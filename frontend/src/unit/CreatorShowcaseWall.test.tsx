import { act, fireEvent, render, screen, waitFor } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { AmbientCoverGallery } from '../components/AmbientCoverGallery'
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
const SHELL_POOL = {
  'GET /api/v2/ambientCovers': () => ({ data: { items: [], next_page_token: null } }),
}

/** Every read except the shell's own cover pool. */
const creatorReads = () => ledger.requests().filter(({ path }) => path !== '/api/v2/ambientCovers')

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

function compact(id: number): string {
  return cover(id).replace('/original/', '/scale_small/')
}

function sceneIssue(
  id: number,
  title: string,
  rating: number | null = 4,
): CreatorShowcaseIssue {
  return {
    issue_id: id,
    issue_number: String(id % 100),
    thread_id: Math.floor(id / 100),
    thread_title: title,
    effective_rating: rating,
    cover_url: cover(id),
  }
}

function makeScene(
  key: string,
  name: string,
  count: number,
  base: number,
  overrides: Partial<CreatorShowcaseScene> = {},
): CreatorShowcaseScene {
  return {
    canonical_creator_key: key,
    display_name: name,
    average_rating: 4.5,
    ratings_count: count,
    credited_roles: ['writer'],
    coverage: COVERAGE,
    issues: Array.from({ length: count }, (_, index) =>
      sceneIssue(base + index, `${name} Series`, 4.5),
    ),
    ...overrides,
  }
}

function makeShowcase(
  scenes: CreatorShowcaseScene[],
  fallback: CreatorShowcaseIssue[] = [],
): CreatorShowcaseResponse {
  return { scenes, fallback: { issues: fallback }, seed: 1, next_page_token: null }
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

function committedSources(): string[] {
  const canvas = screen.getByTestId('ambient-cover-canvas')
  return Array.from(canvas.querySelectorAll('img')).map((image) => image.getAttribute('src') ?? '')
}

function gridColumns(): number {
  const grid = document.querySelector<HTMLElement>('.ambient-cover-canvas__grid')
  const match = grid?.style.gridTemplateColumns.match(/repeat\((\d+)/)
  return Number(match?.[1] ?? 0)
}

function expectBalancedNoNeighbours(srcs: string[], distinct: number) {
  const counts = new Map<string, number>()
  for (const src of srcs) counts.set(src, (counts.get(src) ?? 0) + 1)
  expect(counts.size).toBe(distinct)
  expect(Math.max(...counts.values()) - Math.min(...counts.values())).toBeLessThanOrEqual(1)
  const columns = gridColumns()
  srcs.forEach((src, index) => {
    if (index % columns) expect(src).not.toBe(srcs[index - 1])
    if (index >= columns) expect(src).not.toBe(srcs[index - columns])
  })
}

describe('CreatorShowcaseWall (#7225)', () => {
  beforeEach(() => {
    queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    ledger = installNetworkLedger(api, { handlers: SHELL_POOL })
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

  it('never shows the Scot Eaton case or unrelated fallback art, and never requests the ambient pool', async () => {
    const scot = makeScene('creator:scot', 'Scot Eaton', 2, 100, {
      ratings_count: 1,
      average_rating: 4,
      credited_roles: ['penciler', 'artist'],
      issues: [
        sceneIssue(100, "Showcase '96", 4),
        sceneIssue(101, 'Doom Patrol', null),
      ],
    })
    const fallback = [
      sceneIssue(301, 'X-Men', 5),
      sceneIssue(302, 'BPRD', 5),
      sceneIssue(303, 'Thanos', 5),
    ]
    renderWall(makeShowcase([scot], fallback))

    expect(screen.queryByText('Scot Eaton')).toBeNull()
    expect(screen.queryByTestId('creator-showcase-meta')).toBeNull()
    expect(screen.queryByTestId('ambient-cover-tile')).toBeNull()
    expect(document.body.textContent).not.toContain('X-Men')
    expect(document.body.textContent).not.toContain('BPRD')
    expect(document.body.textContent).not.toContain('Thanos')
    expect(screen.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'empty')
    expect(creatorReads()).toEqual([])
  })

  it('paints only the active creator for 6, 15 and 64-cover scenes and swaps wall and caption together', async () => {
    const sceneA = makeScene('creator:a', 'Creator A', 6, 100)
    const sceneB = makeScene('creator:b', 'Creator B', 15, 200)
    const sceneC = makeScene('creator:c', 'Creator C', 64, 300)
    renderWall(makeShowcase([sceneA, sceneB, sceneC]))

    // First load: no falsely named empty gallery while the first scene stages.
    expect(screen.queryByTestId('creator-showcase-meta')).toBeNull()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    await waitFor(() => expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument())

    const aSources = committedSources()
    expect(aSources.every((src) => src.startsWith('https://comicvine.gamespot.com/a/uploads/scale_small/1/1'))).toBe(true)
    expect(new Set(aSources.slice(0, 6)).size).toBe(6)
    expectBalancedNoNeighbours(aSources, 6)

    // #7536: the Ready wireframe keeps prev/pause/next off screen; the issue
    // allows one clearly labelled browse control, which advances the pool.
    fireEvent.click(screen.getByRole('button', { name: 'Browse the pool' }))
    // The prior complete scene and caption stay coherent until B is ready.
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    expect(committedSources()).toEqual(aSources)
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    await waitFor(() => expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument())
    expect(screen.queryByRole('group', { name: 'Creator A' })).not.toBeInTheDocument()
    const bSources = committedSources()
    expect(bSources.every((src) => src.includes('/scale_small/1/2'))).toBe(true)
    expect(new Set(bSources.slice(0, 15)).size).toBe(15)
    expectBalancedNoNeighbours(bSources, 15)

    fireEvent.click(screen.getByRole('button', { name: 'Browse the pool' }))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    await waitFor(() => expect(screen.getByRole('group', { name: 'Creator C' })).toBeInTheDocument())
    const cSources = committedSources()
    expect(cSources.every((src) => src.includes('/scale_small/1/3'))).toBe(true)
    expect(cSources.length).toBeLessThanOrEqual(64)
    expect(new Set(cSources).size).toBe(cSources.length)
    expect(creatorReads()).toEqual([])
  })

  it('shows full-population roles, average and rated count regardless of visible covers', async () => {
    const alan = makeScene('creator:alan', 'Alan Moore', 6, 100, {
      average_rating: 4.79,
      ratings_count: 56,
      credited_roles: ['artist', 'writer'],
    })
    const coverOnly = makeScene('creator:cover', 'Cover Artist', 6, 200, {
      credited_roles: ['cover'],
    })
    renderWall(makeShowcase([alan, coverOnly]))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    await waitFor(() => expect(screen.getByRole('group', { name: 'Alan Moore' })).toBeInTheDocument())

    const meta = screen.getByTestId('creator-showcase-meta')
    expect(meta).toHaveTextContent('Alan Moore · Writer / Artist')
    expect(meta).toHaveTextContent('Avg 4.8/5 · 56 rated comics')
    expect(meta).toHaveTextContent('Your ratings of these comics')

    fireEvent.click(screen.getByRole('button', { name: 'Browse the pool' }))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    await waitFor(() => expect(screen.getByRole('group', { name: 'Cover Artist' })).toBeInTheDocument())
    expect(screen.getByTestId('creator-showcase-meta')).toHaveTextContent('Cover Artist · Cover artist')
  })

  it('never pages while idle and holds the prior scene while a manual next page resolves', async () => {
    const sceneA = makeScene('creator:a', 'Creator A', 6, 100)
    const sceneB = makeScene('creator:b', 'Creator B', 6, 200)
    let releasePage: (value: CreatorShowcaseResponse) => void = () => {}
    const delayed = new Promise<CreatorShowcaseResponse>((resolve) => {
      releasePage = resolve
    })
    ledger = installNetworkLedger(api, {
      handlers: {
        ...SHELL_POOL,
        'GET /api/v2/creators/showcase': async (request) => ({
          data: request.query.page_token?.[0]
            ? await delayed
            : { ...makeShowcase([sceneA]), next_page_token: 'p2' },
        }),
      },
    })
    vi.useFakeTimers()
    render(
      <QueryWrapper>
        <MemoryRouter>
          <AmbientCoverGallery variant="wall" ownerId={7} />
        </MemoryRouter>
      </QueryWrapper>,
    )
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()

    // #7536: one labelled browse control replaces the prev/pause/next trio.
    expect(screen.getByRole('button', { name: 'Browse the pool' })).toBeInTheDocument()
    for (const name of ['Previous creator', 'Pause slideshow', 'Next creator']) {
      expect(screen.queryByRole('button', { name })).not.toBeInTheDocument()
    }

    // Ten idle minutes neither fetch another page nor leave the committed scene.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10 * 60 * 1000)
    })
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: 'Creator B' })).toBeNull()
    expect(ledger.requests().filter((request) => request.query.page_token)).toEqual([])

    // A manual browse still pages, and the wall keeps the prior scene meanwhile.
    fireEvent.click(screen.getByRole('button', { name: 'Browse the pool' }))
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0)
    })
    expect(ledger.requests().filter((request) => request.query.page_token)).toHaveLength(1)
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: 'Creator B' })).toBeNull()

    await act(async () => {
      releasePage(makeShowcase([sceneB]))
      await vi.advanceTimersByTimeAsync(0)
    })
    await act(async () => {
      await Promise.resolve()
    })
    expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument()
    // Both scenes are loaded now; browsing stays available and the manual step
    // fetched the second page exactly once.
    expect(screen.getByRole('button', { name: 'Browse the pool' })).toBeInTheDocument()
    expect(ledger.requests().filter((request) => request.query.page_token)).toHaveLength(1)
  })

  it('backfills a failed cover from the same creator and skips a scene below six usable covers', async () => {
    const sceneA = makeScene('creator:a', 'Creator A', 7, 100)
    const sceneB = makeScene('creator:b', 'Creator B', 6, 200)
    renderWall(makeShowcase([sceneA, sceneB]))
    const staging = screen.getByTestId('creator-exhibit-staging')
    const firstImage = staging.querySelector('img')!
    fireEvent.error(firstImage)
    await act(async () => {
      await Promise.resolve()
    })
    const remaining = Array.from(screen.getByTestId('creator-exhibit-staging').querySelectorAll('img'))
    expect(remaining.length).toBeGreaterThan(0)
    expect(remaining.every((image) => image.getAttribute('src') !== compact(100))).toBe(true)
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    await waitFor(() => expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument())
    expect(committedSources()).not.toContain(compact(100))

    // Fail one committed cover: six become five, so the scene is skipped to B.
    const committedImage = screen.getByTestId('ambient-cover-canvas').querySelector('img')
    expect(committedImage).not.toBeNull()
    fireEvent.error(committedImage!)
    await act(async () => {
      await Promise.resolve()
    })
    expect(screen.queryByRole('group', { name: 'Creator A' })).toBeNull()
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument()
  })

  it('commits a backfilled staging scene when a non-first cover fails', async () => {
    const sceneA = makeScene('creator:a', 'Creator A', 7, 100)
    renderWall(makeShowcase([sceneA]))
    const stagingImages = Array.from(
      screen.getByTestId('creator-exhibit-staging').querySelectorAll('img'),
    )
    expect(stagingImages.length).toBeGreaterThan(4)
    const middleImage = stagingImages[3]!
    const failedSrc = middleImage.getAttribute('src') ?? ''
    fireEvent.error(middleImage)
    await act(async () => {
      await Promise.resolve()
    })
    const remaining = Array.from(
      screen.getByTestId('creator-exhibit-staging').querySelectorAll('img'),
    )
    expect(remaining.length).toBeGreaterThan(0)
    expect(remaining.every((image) => image.getAttribute('src') !== failedSrc)).toBe(true)
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    await waitFor(() => expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument())
    expect(committedSources()).not.toContain(failedSrc)
  })

  it('commits the staged scene after the canvas resizes while staging', async () => {
    let resize: ((width: number, height: number) => void) | null = null
    class ControlledResizeObserver implements ResizeObserver {
      constructor(private callback: ResizeObserverCallback) {}
      observe(): void {
        resize = (width, height) => {
          // SAFETY: the exhibit canvas reads only contentRect; this stub entry carries that field.
          this.callback([{ contentRect: { width, height } } as ResizeObserverEntry], this)
        }
        resize(1200, 700)
      }
      unobserve(): void {}
      disconnect(): void {}
    }
    vi.stubGlobal('ResizeObserver', ControlledResizeObserver)
    renderWall(makeShowcase([makeScene('creator:a', 'Creator A', 6, 100)]))
    expect(screen.queryByRole('group', { name: 'Creator A' })).toBeNull()
    expect(resize).not.toBeNull()
    await act(async () => {
      resize!(900, 600)
    })
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    await waitFor(() => expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument())
    expect(committedSources().length).toBeGreaterThan(0)
  })

  it('keeps the prev/pause/next trio off the Ready wall and offers one labelled browse control (#7536)', async () => {
    // Approved spec v1 (issue 7496 comment 7888854041), State 1 Ready:
    // "Not on screen: ... ‹ ⏸ › controls". Issue 7536 allows either removal or
    // "a clearly labelled 'Browse the pool' control"; this wall renders only
    // that single labelled control.
    renderWall(makeShowcase([makeScene('creator:a', 'Creator A', 6, 100), makeScene('creator:b', 'Creator B', 6, 200)]))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Browse the pool' })).toBeInTheDocument(),
    )
    for (const name of ['Previous creator', 'Pause slideshow', 'Play slideshow', 'Next creator']) {
      expect(screen.queryByRole('button', { name })).not.toBeInTheDocument()
    }
  })

  it('ignores late decode callbacks from an unmounted scene', async () => {
    const sceneA = makeScene('creator:a', 'Creator A', 6, 100)
    const sceneB = makeScene('creator:b', 'Creator B', 6, 200)
    renderWall(makeShowcase([sceneA, sceneB]))
    const oldStaging = screen.getByTestId('creator-exhibit-staging')
    const oldImage = oldStaging.querySelector('img')!
    await loadImages(oldStaging)
    await waitFor(() => expect(screen.getByRole('group', { name: 'Creator A' })).toBeInTheDocument())
    fireEvent.click(screen.getByRole('button', { name: 'Browse the pool' }))
    await loadImages(screen.getByTestId('creator-exhibit-staging'))
    await waitFor(() => expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument())
    fireEvent.load(oldImage)
    await act(async () => {
      await Promise.resolve()
    })
    expect(screen.getByRole('group', { name: 'Creator B' })).toBeInTheDocument()
    expect(screen.queryByRole('group', { name: 'Creator A' })).toBeNull()
  })
})
