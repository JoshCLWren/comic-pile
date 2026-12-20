/**
 * Issue #6869 regression guard: page advancement follows whether a page was
 * consumed, not how many of its covers happened to load. A page whose covers
 * all fail must still page forward, and a run of empty or failed pages must
 * stop at a bound with a deliberate retry instead of spinning.
 */
import { act, fireEvent, render, screen } from '../test/renderWithQueryClient'
import { MemoryRouter } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { AmbientCoverGallery } from '../components/AmbientCoverGallery'
import api from '../services/api'
import { installNetworkLedger, type NetworkLedger } from '../test/network-budget/requestLedger'
import type {
  CreatorShowcasePageParams,
  CreatorShowcaseResponse,
  CreatorShowcaseScene,
} from '../services/api-creators'

type ShowcaseResponder = (params: CreatorShowcasePageParams) => Promise<CreatorShowcaseResponse>

const SHOWCASE = '/api/v2/creators/showcase'
const originalAdapter = api.defaults.adapter
let ledger: NetworkLedger
let respondWith: ShowcaseResponder = async () => page(1, [], null)

const INTERVAL = 13000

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
  dispatch(next: boolean): void {
    this.matches = next
    this.dispatchEvent(new Event('change'))
  }
}

function scene(id: number, issueIds: number[] = [id]): CreatorShowcaseScene {
  return {
    canonical_creator_key: `creator:${id}`,
    display_name: `Creator ${id}`,
    average_rating: 4,
    ratings_count: 5,
    credited_roles: ['writer'],
    coverage: COVERAGE,
    issues: issueIds.map((issueId) => ({
      issue_id: issueId,
      issue_number: '1',
      thread_id: issueId,
      thread_title: `Series ${issueId}`,
      effective_rating: 4,
      cover_url: `https://img/${issueId}.jpg`,
    })),
  }
}

function page(seed: number, sceneIds: number[], next: string | null): CreatorShowcaseResponse {
  return { scenes: sceneIds.map((id) => scene(id)), fallback: { issues: [] }, seed, next_page_token: next }
}

function renderGallery() {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <AmbientCoverGallery variant="strip" />
      </MemoryRouter>
    </QueryClientProvider>,
  )
}

async function settle(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

/** Let `count` slideshow intervals pass, flushing chained page reads between them. */
async function tick(count = 1) {
  for (let i = 0; i < count; i += 1) {
    await settle(INTERVAL)
    for (let flush = 0; flush < 10; flush += 1) await settle(0)
  }
}

/** Fail every mounted cover, re-querying because each failure re-renders. */
function failAllCovers(container: HTMLElement) {
  for (;;) {
    const image = container.querySelector('img')
    if (!image) return
    fireEvent.error(image)
  }
}

function tokensRequested(): Array<string | undefined> {
  return ledger
    .requests()
    .filter((request) => request.path === SHOWCASE)
    .map((request) => request.query.page_token?.[0])
}

describe('AmbientCoverGallery showcase paging guard (#6869)', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    vi.stubGlobal(
      'matchMedia',
      vi.fn((query: string) => new FakeMediaQueryList(false, query)),
    )
    respondWith = async () => page(1, [], null)
    ledger = installNetworkLedger(api, {
      handlers: {
        [`GET ${SHOWCASE}`]: async (request) => ({
          data: await respondWith({ pageToken: request.query.page_token?.[0] }),
        }),
      },
    })
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
    api.defaults.adapter = originalAdapter
  })

  it('requests the next page when every cover on the current page fails to load', async () => {
    respondWith = async (params) => {
      if (!params.pageToken) return page(1, [1], 'p2')
      if (params.pageToken === 'p2') return page(1, [2], null)
      throw new Error(`unexpected page ${params.pageToken}`)
    }
    const { container } = renderGallery()
    await settle()
    expect(container.querySelector('img')).toHaveAttribute('src', expect.stringContaining('1.jpg'))

    failAllCovers(container)
    expect(container.querySelector('img')).toBeNull()

    await tick(1)

    expect(tokensRequested()).toEqual([undefined, 'p2'])
    expect(container.querySelector('img')).toHaveAttribute('src', expect.stringContaining('2.jpg'))
    expect(screen.getByRole('link', { name: 'Creator 2' })).toBeInTheDocument()
  })

  it('stops after a bounded run of empty pages and recovers through an explicit retry', async () => {
    let firstPage = page(1, [1], 'p2')
    respondWith = async (params) => {
      if (!params.pageToken) return firstPage
      // Every follow-up page is empty, but keeps claiming another page.
      if (params.pageToken === 'p2') return page(1, [], 'p3')
      if (params.pageToken === 'p3') return page(1, [], 'p4')
      if (params.pageToken === 'p4') return page(1, [], 'p5')
      throw new Error(`requested past the bound: ${params.pageToken}`)
    }
    const { container } = renderGallery()
    await settle()
    failAllCovers(container)

    await tick(1)

    // Three consecutive pages produced nothing visible, so the fourth is not
    // requested and the gallery surfaces a terminal, retryable state.
    expect(tokensRequested()).toEqual([undefined, 'p2', 'p3', 'p4'])
    expect(screen.getByTestId('creator-showcase-stalled')).toBeInTheDocument()

    await tick(3)
    expect(tokensRequested()).toEqual([undefined, 'p2', 'p3', 'p4'])

    firstPage = page(2, [9], null)
    fireEvent.click(screen.getByTestId('showcase-retry'))
    await settle()

    expect(tokensRequested()).toEqual([undefined, 'p2', 'p3', 'p4', undefined])
    expect(screen.getByRole('link', { name: 'Creator 9' })).toBeInTheDocument()
    expect(screen.queryByTestId('creator-showcase-stalled')).not.toBeInTheDocument()
  })

  it('gives a fresh exhibition its own full run of empty pages after an automatic restart', async () => {
    let firstPages = 0
    respondWith = async (params) => {
      if (!params.pageToken) {
        firstPages += 1
        // The first exhibition shows one scene; the restarted one starts empty.
        return firstPages === 1 ? page(1, [1], 'p2') : page(2, [], 'q2')
      }
      if (params.pageToken === 'p2') return page(1, [], 'p3')
      if (params.pageToken === 'p3') return page(1, [], null)
      if (params.pageToken === 'q2') return page(2, [], 'q3')
      if (params.pageToken === 'q3') return page(2, [], 'q4')
      if (params.pageToken === 'q4') return page(2, [], 'q5')
      throw new Error(`requested past the bound: ${params.pageToken}`)
    }
    const { container } = renderGallery()
    await settle()
    failAllCovers(container)

    // Two empty pages exhaust the first exhibition, which restarts on a new seed.
    await tick(1)
    expect(tokensRequested()).toEqual([undefined, 'p2', 'p3', undefined])
    expect(screen.queryByTestId('creator-showcase-stalled')).not.toBeInTheDocument()

    // The new exhibition gets three empty follow-up pages of its own before
    // stopping, instead of inheriting the two the old exhibition used.
    await tick(3)
    expect(tokensRequested()).toEqual([undefined, 'p2', 'p3', undefined, 'q2', 'q3', 'q4'])
    expect(screen.getByTestId('creator-showcase-stalled')).toBeInTheDocument()
  })

  it('advances normal pages exactly once per exhaustion', async () => {
    respondWith = async (params) => {
      if (!params.pageToken) return page(1, [1, 2], 'p2')
      if (params.pageToken === 'p2') return page(1, [3, 4], 'p3')
      if (params.pageToken === 'p3') return page(1, [5], null)
      throw new Error(`unexpected page ${params.pageToken}`)
    }
    renderGallery()
    await settle()
    expect(screen.getByRole('link', { name: 'Creator 1' })).toBeInTheDocument()

    await tick(4)

    expect(screen.getByRole('link', { name: 'Creator 5' })).toBeInTheDocument()
    expect(tokensRequested()).toEqual([undefined, 'p2', 'p3'])
  })

  it('still renders covers that load and rotates after a partial failure', async () => {
    respondWith = async (params) => {
      if (!params.pageToken) {
        return {
          scenes: [scene(1, [1, 101]), scene(2)],
          fallback: { issues: [] },
          seed: 1,
          next_page_token: null,
        }
      }
      throw new Error(`unexpected page ${params.pageToken}`)
    }
    const { container } = renderGallery()
    await settle()
    expect(container.querySelectorAll('img')).toHaveLength(2)

    fireEvent.error(container.querySelectorAll('img')[0])

    expect(container.querySelectorAll('img')).toHaveLength(1)
    expect(container.querySelector('img')).toHaveAttribute('src', expect.stringContaining('101.jpg'))
    expect(screen.getByRole('link', { name: 'Creator 1' })).toBeInTheDocument()

    await tick(1)

    expect(screen.getByRole('link', { name: 'Creator 2' })).toBeInTheDocument()
    expect(container.querySelector('img')).toHaveAttribute('src', expect.stringContaining('2.jpg'))
  })
})
