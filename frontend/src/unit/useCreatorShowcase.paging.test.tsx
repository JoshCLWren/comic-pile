/**
 * Issue #6869: the creator showcase advances into new pages of a seeded
 * exhibition instead of looping one fixed batch. The traversal hook and the
 * slideshow are driven together the way AmbientCoverGallery wires them.
 */
import { act, renderHook } from '../test/renderWithQueryClient'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { useMemo, type ReactNode } from 'react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useCreatorShowcase, type CreatorShowcaseApi } from '../hooks/useCreatorShowcase'
import { useShowcaseSlideshow } from '../hooks/useShowcaseSlideshow'
import type {
  CreatorShowcasePageParams,
  CreatorShowcaseResponse,
  CreatorShowcaseScene,
} from '../services/api-creators'

const INTERVAL = 1000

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

function scene(id: number): CreatorShowcaseScene {
  return {
    canonical_creator_key: `creator:${id}`,
    display_name: `Creator ${id}`,
    average_rating: 4,
    ratings_count: 5,
    credited_roles: ['writer'],
    coverage: COVERAGE,
    issues: [
      {
        issue_id: id,
        issue_number: '1',
        thread_id: id,
        thread_title: `Series ${id}`,
        effective_rating: 4,
        cover_url: `https://img/${id}.jpg`,
      },
    ],
  }
}

function page(seed: number, ids: number[], next: string | null): CreatorShowcaseResponse {
  return { scenes: ids.map(scene), fallback: { issues: [] }, seed, next_page_token: next }
}

type PageRead = () => Promise<CreatorShowcaseResponse>

function served(response: CreatorShowcaseResponse): PageRead {
  return async () => response
}

/** Ten creators over three pages; each first-page read starts a new seed. */
function fakeApi(overrides: Array<[string, PageRead]> = []) {
  let exhibitions = 0
  const firsts = [page(1, [1, 2, 3, 4], 'p2'), page(2, [11, 12, 13, 14], 'q2')]
  const table = new Map<string, PageRead>([
    ['p2', served(page(1, [5, 6, 7, 8], 'p3'))],
    ['p3', served(page(1, [9, 10], null))],
    ['q2', served(page(2, [15], null))],
    ...overrides,
  ])
  const getShowcase = vi.fn(async (params: CreatorShowcasePageParams = {}) => {
    if (!params.pageToken) {
      const first = firsts[Math.min(exhibitions, firsts.length - 1)]
      exhibitions += 1
      return first
    }
    const read = table.get(params.pageToken)
    if (!read) throw new Error(`unknown page ${params.pageToken}`)
    return read()
  })
  return { getShowcase } satisfies CreatorShowcaseApi
}

function tokensRequested(api: ReturnType<typeof fakeApi>): Array<string | undefined> {
  return api.getShowcase.mock.calls.map(([params]) => params?.pageToken)
}

function useShowcase(api: CreatorShowcaseApi, autoPage: boolean, suspended: boolean) {
  const traversal = useCreatorShowcase(api)
  const keys = useMemo(
    () => (traversal.data?.scenes ?? []).map((s) => s.canonical_creator_key),
    [traversal.data],
  )
  const paging = useMemo(
    () => ({
      hasMore: traversal.hasMore,
      isLoading: traversal.isLoading,
      isSinglePage: traversal.isSinglePage,
      exhibition: traversal.exhibition,
      loadMore: traversal.loadMore,
      restart: traversal.restart,
    }),
    [
      traversal.hasMore,
      traversal.isLoading,
      traversal.isSinglePage,
      traversal.exhibition,
      traversal.loadMore,
      traversal.restart,
    ],
  )
  const slideshow = useShowcaseSlideshow({
    count: keys.length,
    intervalMs: autoPage ? INTERVAL : 15_000,
    autoPage,
    suspended,
    reducedMotion: false,
    keys,
    paging,
  })
  return { current: keys[slideshow.index], slideshow }
}

function setVisibility(state: DocumentVisibilityState) {
  Object.defineProperty(document, 'visibilityState', { value: state, configurable: true })
  act(() => {
    document.dispatchEvent(new Event('visibilitychange'))
  })
}

async function settle(ms = 0) {
  await act(async () => {
    await vi.advanceTimersByTimeAsync(ms)
  })
}

/** Let `count` slideshow intervals pass, rendering between them as a browser would. */
async function tick(count: number) {
  for (let i = 0; i < count; i += 1) {
    await settle(INTERVAL)
    // Page reads resolve and chain (an empty page asks for the next) between ticks.
    for (let flush = 0; flush < 8; flush += 1) await settle(1)
  }
}

function mount(api: CreatorShowcaseApi, autoPage = true) {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  return renderHook(({ suspended }) => useShowcase(api, autoPage, suspended), {
    wrapper,
    initialProps: { suspended: false },
  })
}

describe('creator showcase paging (#6869)', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    setVisibility('visible')
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  it('shows every creator across pages before any repeat, fetching each page once', async () => {
    const api = fakeApi()
    const { result } = mount(api)
    await settle()
    const seen = [result.current.current]
    for (let step = 0; step < 9; step += 1) {
      await tick(1)
      seen.push(result.current.current)
    }
    expect(seen).toEqual(Array.from({ length: 10 }, (_, i) => `creator:${i + 1}`))
    expect(tokensRequested(api)).toEqual([undefined, 'p2', 'p3'])
  })

  it('rotates loaded Roll scenes for ten idle minutes without fetching, but manual Next can page', async () => {
    const api = fakeApi()
    const { result } = mount(api, false)
    await settle()
    for (let step = 1; step <= 40; step += 1) {
      await settle(15_000)
      expect(result.current.current).toBe(`creator:${1 + (step % 4)}`)
    }
    expect(tokensRequested(api)).toEqual([undefined])
    for (let step = 0; step < 4; step += 1) {
      act(() => result.current.slideshow.next())
      await settle()
    }
    expect(tokensRequested(api)).toEqual([undefined, 'p2'])
    expect(result.current.current).toBe('creator:5')
  })

  it('keeps the Roll scene and request count unchanged during suspended phases', async () => {
    const api = fakeApi()
    const { result, rerender } = mount(api, false)
    await settle()
    await settle(15_000)
    expect(result.current.current).toBe('creator:2')

    rerender({ suspended: true })
    await settle(45_000)
    expect(result.current.current).toBe('creator:2')
    expect(tokensRequested(api)).toEqual([undefined])

    rerender({ suspended: false })
    await settle(15_000)
    expect(result.current.current).toBe('creator:3')
    expect(tokensRequested(api)).toEqual([undefined])
  })

  it('reuses the first page on a same-day remount and refreshes after local midnight', async () => {
    vi.setSystemTime(new Date(2026, 11, 20, 12))
    const api = fakeApi()
    const client = new QueryClient({ defaultOptions: { queries: { retry: false } } })
    const wrapper = ({ children }: { children: ReactNode }) => (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    )
    const mountQuery = () => renderHook(() => useCreatorShowcase(api), { wrapper })
    const first = mountQuery()
    await settle(1)
    expect(first.result.current.exhibition).toBe(1)
    first.unmount()

    vi.setSystemTime(new Date(2026, 11, 20, 23, 59))
    const sameDay = mountQuery()
    await settle(1)
    expect(sameDay.result.current.exhibition).toBe(1)
    expect(tokensRequested(api)).toEqual([undefined])
    sameDay.unmount()

    vi.setSystemTime(new Date(2026, 11, 21, 0, 1))
    const nextDay = mountQuery()
    await settle(1)
    expect(nextDay.result.current.exhibition).toBe(2)
    expect(tokensRequested(api)).toEqual([undefined, undefined])
  })

  it('does not fetch while advancing inside a page', async () => {
    const api = fakeApi()
    const { result } = mount(api)
    await settle()
    await tick(3)
    expect(result.current.current).toBe('creator:4')
    expect(api.getShowcase).toHaveBeenCalledTimes(1)
  })

  it('moves next and previous across a page boundary', async () => {
    const api = fakeApi()
    const { result } = mount(api)
    await settle()
    act(() => result.current.slideshow.togglePlayPause())
    for (let step = 0; step < 4; step += 1) {
      act(() => result.current.slideshow.next())
      await settle()
    }
    expect(result.current.current).toBe('creator:5')
    act(() => result.current.slideshow.previous())
    expect(result.current.current).toBe('creator:4')
    act(() => result.current.slideshow.next())
    expect(result.current.current).toBe('creator:5')
    expect(tokensRequested(api)).toEqual([undefined, 'p2'])
  })

  it('keeps the current scene while a delayed page resolves, without duplicate requests', async () => {
    let release: (value: CreatorShowcaseResponse) => void = () => {}
    const delayed = () =>
      new Promise<CreatorShowcaseResponse>((resolve) => {
        release = resolve
      })
    const api = fakeApi([['p2', delayed]])
    const { result } = mount(api)
    await settle()
    await tick(3)
    expect(result.current.current).toBe('creator:4')
    await tick(4)
    expect(result.current.current).toBe('creator:4')
    expect(tokensRequested(api)).toEqual([undefined, 'p2'])
    await act(async () => {
      release(page(1, [5, 6, 7, 8], 'p3'))
      await vi.advanceTimersByTimeAsync(0)
    })
    expect(result.current.current).toBe('creator:5')
  })

  it('skips an empty page to the next one', async () => {
    const api = fakeApi([['p2', served(page(1, [], 'p3'))]])
    const { result } = mount(api)
    await settle()
    await tick(4)
    expect(result.current.current).toBe('creator:9')
    expect(tokensRequested(api)).toEqual([undefined, 'p2', 'p3'])
  })

  it('starts a new exhibition after the last page, and after a failed page', async () => {
    const api = fakeApi([['p3', async () => Promise.reject(new Error('boom'))]])
    const { result } = mount(api)
    await settle()
    await tick(8)
    expect(result.current.current).toBe('creator:11')
    expect(tokensRequested(api)).toEqual([undefined, 'p2', 'p3', undefined])
  })

  it('makes no request while explicitly paused or hidden', async () => {
    const api = fakeApi()
    const { result } = mount(api)
    await settle()
    await tick(3)
    act(() => result.current.slideshow.togglePlayPause())
    await tick(5)
    act(() => result.current.slideshow.togglePlayPause())
    setVisibility('hidden')
    await tick(5)
    expect(result.current.current).toBe('creator:4')
    expect(api.getShowcase).toHaveBeenCalledTimes(1)
    setVisibility('visible')
    await tick(1)
    expect(result.current.current).toBe('creator:5')
    expect(tokensRequested(api)).toEqual([undefined, 'p2'])
  })

  it('keeps a bounded history and the current scene when the oldest page drops', async () => {
    const api = fakeApi([
      ['p3', served(page(1, [9, 10], 'p4'))],
      ['p4', served(page(1, [16, 17], null))],
    ])
    const { result } = mount(api)
    await settle()
    await tick(10)
    expect(result.current.current).toBe('creator:16')
    expect(tokensRequested(api)).toEqual([undefined, 'p2', 'p3', 'p4'])
    act(() => result.current.slideshow.togglePlayPause())
    act(() => result.current.slideshow.previous())
    expect(result.current.current).toBe('creator:10')
    for (let step = 0; step < 12; step += 1) {
      act(() => result.current.slideshow.previous())
    }
    // Page one left the window, so history stops at page two's first scene.
    expect(result.current.current).toBe('creator:5')
    expect(api.getShowcase).toHaveBeenCalledTimes(4)
  })

  it('does not loop on a failed restart and allows a later manual retry', async () => {
    let attempts = 0
    const getShowcase = vi.fn(async (params: CreatorShowcasePageParams = {}) => {
      if (params.pageToken) return page(1, [2], null)
      attempts += 1
      if (attempts === 1) return page(1, [1], 'p2')
      if (attempts === 2) {
        throw new Error('restart failed')
      }
      return page(2, [3], null)
    })
    const { result } = mount({ getShowcase })
    await settle()
    act(() => result.current.slideshow.togglePlayPause())
    act(() => result.current.slideshow.next())
    await settle()
    expect(result.current.current).toBe('creator:2')
    act(() => result.current.slideshow.next())
    await settle(1)
    await settle(20)
    await tick(2)
    expect(getShowcase).toHaveBeenCalledTimes(3)
    expect(result.current.current).toBe('creator:2')
    act(() => result.current.slideshow.next())
    await settle()
    expect(getShowcase).toHaveBeenCalledTimes(4)
    expect(result.current.current).toBe('creator:3')
  })

  it.each(['paused', 'hidden'])('stops an automatic empty-page chain when %s', async (reason) => {
    let release: (value: CreatorShowcaseResponse) => void = () => {}
    const api = fakeApi([['p2', () => new Promise((resolve) => { release = resolve })]])
    const { result } = mount(api)
    await settle()
    await tick(4)
    if (reason === 'hidden') setVisibility('hidden')
    else act(() => result.current.slideshow.togglePlayPause())
    release(page(1, [], 'p3'))
    await tick(2)
    expect(result.current.current).toBe('creator:4')
    expect(tokensRequested(api)).toEqual([undefined, 'p2'])
    if (reason === 'hidden') setVisibility('visible')
    else act(() => result.current.slideshow.togglePlayPause())
    await tick(1)
    expect(result.current.current).toBe('creator:9')
    expect(tokensRequested(api)).toEqual([undefined, 'p2', 'p3'])
  })

  it('wraps a single-page exhibition without refetching', async () => {
    const api: CreatorShowcaseApi = { getShowcase: vi.fn(async () => page(3, [1, 2], null)) }
    const { result } = mount(api)
    await settle()
    await tick(2)
    expect(result.current.current).toBe('creator:1')
    expect(api.getShowcase).toHaveBeenCalledTimes(1)
  })
})
