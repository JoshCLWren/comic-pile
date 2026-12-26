import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'

// The generated client is produced by the API contract generator; mock it so
// the test does not depend on build artifacts.
vi.mock('../generated/nativeV2Client', () => ({
  createNativeV2Client: vi.fn(() => ({
    coverPool: vi.fn(),
  })),
}))

import { createNativeV2Client } from '../generated/nativeV2Client'
import { useAmbientCovers } from '../hooks/useAmbientCovers'

const mockCoverPool = createNativeV2Client().coverPool as ReturnType<typeof vi.fn>

const ownerId = 7
const tileCount = 12

const poolPage = {
  items: Array.from({ length: 12 }, (_, i) => ({
    issue_id: 100 + i,
    image_url: `https://comicvine.gamespot.com/uploads/scale_small/${100 + i}.jpg`,
  })),
  next_page_token: null,
}

beforeEach(() => {
  mockCoverPool.mockResolvedValue(poolPage)
  // jsdom may not implement matchMedia; stub it so rotation is active and the
  // 12s timer actually schedules.
  vi.stubGlobal('matchMedia', vi.fn((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    addListener: vi.fn(),
    removeListener: vi.fn(),
    dispatchEvent: vi.fn(() => true),
  })))
})

afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('fetches covers once on mount and does not refetch on a timer', async () => {
  vi.useFakeTimers()
  const wall = renderHook(
    ({ tileCount, ownerId }) => useAmbientCovers(tileCount, { ownerId }),
    { initialProps: { tileCount, ownerId } }
  )

  console.log('error:', wall.result.error)
  console.log('current keys:', Object.keys(wall.result.current || {}))
  console.log('active:', (wall.result.current as any)?.active)
  console.log('covers:', (wall.result.current as any)?.covers?.length)
  console.log('coverPool calls:', mockCoverPool.mock.calls.length)

  // Flush any pending timer-driven updates (e.g. useSyncExternalStore hydration)
  act(() => {
    vi.advanceTimersByTime(100)
  })

  console.log('after advance - coverPool calls:', mockCoverPool.mock.calls.length)

  await vi.waitFor(() => {
    expect(mockCoverPool).toHaveBeenCalledTimes(1)
  })

  const callCountAfterMount = mockCoverPool.mock.calls.length
  expect(callCountAfterMount).toBe(1)

  // Advance past the rotation timer interval (12s). With the fix, rotation
  // only reshuffles client-side and never triggers coverPool again.
  act(() => {
    vi.advanceTimersByTime(12000)
  })

  expect(mockCoverPool).toHaveBeenCalledTimes(callCountAfterMount)

  wall.unmount()
})
