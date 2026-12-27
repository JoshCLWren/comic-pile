import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, fireEvent, render, waitFor } from '../test/renderWithQueryClient'
import { afterEach, expect, it, vi } from 'vitest'
import ConnectedAmbientCoverCanvas, { type ConnectedAmbientCoverCanvasProps } from '../components/ConnectedAmbientCoverCanvas'
import api from '../services/api'
import { installNetworkLedger, type RecordedRequest } from '../test/network-budget/requestLedger'

const original = api.defaults.adapter
afterEach(() => {
  api.defaults.adapter = original
  vi.restoreAllMocks()
})

function deferred<T>() {
  let resolve!: (value: T) => void
  const promise = new Promise<T>(complete => { resolve = complete })
  return { promise, resolve }
}

function art(id: number) {
  return `https://comicvine.gamespot.com/a/uploads/original/1/${id}.jpg`
}

function page(ids: number[], next: string | null = null) {
  return {
    items: ids.map(id => ({ issue_id: id, issue_number: String(id), image_url: id ? art(id) : '  ' })),
    next_page_token: next,
  }
}

function fixture(response: (request: RecordedRequest) => ReturnType<typeof page> | Promise<ReturnType<typeof page>>,
  initial: Partial<ConnectedAmbientCoverCanvasProps> = {},
) {
  const cache = new QueryClient()
  const ledger = installNetworkLedger(api, {
    handlers: {
      'GET /api/v2/ambientCovers': async request => ({ data: await response(request) }),
    },
  })
  const view = (props: Partial<ConnectedAmbientCoverCanvasProps>) => (
    <QueryClientProvider client={cache}>
      <ConnectedAmbientCoverCanvas width={150} height={100} ownerId={1} {...props} />
    </QueryClientProvider>
  )
  const { rerender, container } = render(view(initial))
  const images = () => Array.from(container.querySelectorAll('img'))
  const sources = () => images().map(image => image.src)
  return { images, sources, update: (props: Partial<ConnectedAmbientCoverCanvasProps>) => rerender(view(props)), ...ledger }
}

it('asks only for the deficit, deduplicates compact art, and backfills a failed tile', async () => {
  const wall = fixture(request => {
    switch (request.query.page_token?.[0]) {
      case 'second': return page([2], 'third')
      case 'third': return page([3], 'fourth')
      case 'fourth': return page([3, 4, 5, 6, 7, 8, 9, 10, 11, 12], 'last')
      case 'last': return page([13])
      default: return page([0, 1], 'second')
    }
  })
  const compact = (id: number) => art(id).replace('/original/', '/scale_small/')
  await waitFor(() => expect(wall.sources()).toEqual([compact(1), compact(2)]))
  fireEvent.error(wall.images()[0])
  await waitFor(() => expect(wall.sources()).toEqual([compact(2), compact(3)]))
  wall.update({ width: 312, height: 300 })
  await waitFor(() => expect(new Set(wall.sources()).size).toBe(12))
  expect(wall.requests().map(req => req.query.limit[0])).toEqual(['2', '1', '1', '10', '1'])
  expect(wall.images()).toHaveLength(12)
  for (const image of wall.images()) {
    expect(image).toHaveAttribute('fetchpriority', 'low')
    expect(image).toHaveAttribute('loading', 'lazy')
  }
  wall.update({ width: 150, height: 100 })
  expect(wall.images()).toHaveLength(2)
  expect(wall.requests()).toHaveLength(5)
})

it('drops a failed spotlight cover instead of repainting its broken art (#6870)', async () => {
  const compact = (id: number) => art(id).replace('/original/', '/scale_small/')
  const wall = fixture(() => page([7, 8, 9]), {
    spotlight: [
      { id: 101, coverUrl: art(101) },
      { id: 102, coverUrl: art(102) },
    ],
  })
  await waitFor(() => expect(wall.sources()).toEqual([compact(101), compact(102)]))
  fireEvent.error(wall.images()[0]!)
  await waitFor(() => expect(wall.sources()).toEqual([compact(102), compact(7)]))
})

it('keeps a painted cover under a replacement until it decodes', async () => {
  const wall = fixture(req => req.sequence === 1 ? page([1, 2], 'more') : page([3]))
  await waitFor(() => expect(wall.images()).toHaveLength(2))
  const prior = wall.images()[1]
  fireEvent.load(prior)
  fireEvent.error(wall.images()[0])
  await waitFor(() => expect(wall.images()).toHaveLength(3))
  const replacement = wall.images()[2]
  const decode = deferred<void>()
  replacement.decode = () => decode.promise
  fireEvent.load(replacement)
  expect(prior).toBeInTheDocument()
  await act(async () => decode.resolve())
  expect(prior).not.toBeInTheDocument()
  expect(replacement).toBeInTheDocument()
})

it('holds late pages while hidden or paused and never paints another reader’s cache', async () => {
  const pending = deferred<ReturnType<typeof page>>()
  const visibility = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden')
  const wall = fixture(req => req.sequence === 1 ? pending.promise : page([8, 9]))
  expect(wall.requests()).toHaveLength(0)
  visibility.mockReturnValue('visible')
  fireEvent(document, new Event('visibilitychange'))
  await waitFor(() => expect(wall.requests()).toHaveLength(1))
  wall.update({ paused: true })
  pending.resolve(page([1], 'continue'))
  await waitFor(() => expect(wall.pending()).toBe(0))
  wall.update({ suspended: true })
  expect(wall.images()).toHaveLength(0)
  expect(wall.requests()).toHaveLength(1)
  wall.update({ ownerId: 2 })
  await waitFor(() => expect(wall.sources()[0]).toContain('/8.jpg'))
  wall.update({ ownerId: 1, enabled: false })
  expect(wall.images()).toHaveLength(0)
  expect(wall.requests()).toHaveLength(2)
})

it('asks for covers once and reuses the loaded pool while the wall rotates', async () => {
  vi.useFakeTimers()
  try {
    const wall = fixture(() => page(Array.from({ length: 15 }, (_, index) => index + 1), 'more'))
    await act(async () => { await vi.advanceTimersByTimeAsync(0) })
    await act(async () => { await Promise.resolve() })
    expect(wall.requests()).toHaveLength(1)
    const initial = wall.sources()
    expect(initial).toHaveLength(2)
    await act(async () => { await vi.advanceTimersByTimeAsync(36000) })
    expect(wall.requests()).toHaveLength(1)
    expect(wall.sources()).toHaveLength(2)
    expect(wall.sources()).not.toEqual(initial)
  } finally {
    vi.useRealTimers()
  }
})

it('stops at the page bound even when every page is unusable and has a fresh token', async () => {
  const wall = fixture(req => page([0], String(req.sequence)))
  await waitFor(() => expect(wall.requests()).toHaveLength(16))
  await waitFor(() => expect(wall.pending()).toBe(0))
  wall.update({ width: 312, height: 300 })
  expect(wall.requests()).toHaveLength(16)
  expect(wall.images()).toHaveLength(0)
})
