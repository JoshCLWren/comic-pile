import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  useShowcaseSlideshow,
  type ShowcaseSlideshowPaging,
} from '../hooks/useShowcaseSlideshow'

function setVisibility(state: DocumentVisibilityState) {
  Object.defineProperty(document, 'visibilityState', { value: state, configurable: true })
  document.dispatchEvent(new Event('visibilitychange'))
}

class FakeMediaQueryList extends EventTarget implements MediaQueryList {
  onchange: MediaQueryList['onchange'] = null
  constructor(public matches: boolean, readonly media: string) {
    super()
  }
  addListener(): void {}
  removeListener(): void {}
  dispatch(next: boolean): void {
    this.matches = next
    this.dispatchEvent(new Event('change'))
  }
}

function mockMatchMedia(matches: boolean) {
  const media = new FakeMediaQueryList(matches, '(prefers-reduced-motion: reduce)')
  vi.stubGlobal('matchMedia', vi.fn(() => media))
  return media
}

describe('useShowcaseSlideshow', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    setVisibility('visible')
    mockMatchMedia(false)
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })

  it('auto-advances on the configured interval', () => {
    const { result } = renderHook(() => useShowcaseSlideshow({ count: 3, intervalMs: 12000 }))
    expect(result.current.index).toBe(0)

    act(() => { vi.advanceTimersByTime(12000) })
    expect(result.current.index).toBe(1)

    act(() => { vi.advanceTimersByTime(12000) })
    expect(result.current.index).toBe(2)

    act(() => { vi.advanceTimersByTime(12000) })
    expect(result.current.index).toBe(0)
  })

  it('supports previous/next controls', () => {
    const { result } = renderHook(() => useShowcaseSlideshow({ count: 3, intervalMs: 12000 }))

    act(() => { result.current.next() })
    expect(result.current.index).toBe(1)

    act(() => { result.current.previous() })
    expect(result.current.index).toBe(0)

    act(() => { result.current.previous() })
    expect(result.current.index).toBe(2)
  })

  it('pauses and resumes with the play/pause toggle', () => {
    const { result } = renderHook(() => useShowcaseSlideshow({ count: 2, intervalMs: 12000 }))

    act(() => { result.current.togglePlayPause() })
    expect(result.current.isExplicitlyPaused).toBe(true)
    act(() => { vi.advanceTimersByTime(24000) })
    expect(result.current.index).toBe(0)

    act(() => { result.current.togglePlayPause() })
    expect(result.current.isExplicitlyPaused).toBe(false)
    act(() => { vi.advanceTimersByTime(12000) })
    expect(result.current.index).toBe(1)
  })

  it('does not auto-advance when prefers-reduced-motion is enabled', () => {
    mockMatchMedia(true)
    const { result } = renderHook(() => useShowcaseSlideshow({ count: 3, intervalMs: 12000 }))
    expect(result.current.isPlaying).toBe(false)

    act(() => { vi.advanceTimersByTime(30000) })
    expect(result.current.index).toBe(0)
  })

  it('pauses while the document is hidden and resumes when visible again', () => {
    const { result } = renderHook(() => useShowcaseSlideshow({ count: 3, intervalMs: 12000 }))

    act(() => { setVisibility('hidden') })
    act(() => { vi.advanceTimersByTime(24000) })
    expect(result.current.index).toBe(0)

    act(() => { setVisibility('visible') })
    act(() => { vi.advanceTimersByTime(12000) })
    expect(result.current.index).toBe(1)
  })

  it('never auto-resumes an explicit pause after visibility or interaction changes', () => {
    const { result } = renderHook(() => useShowcaseSlideshow({ count: 3, intervalMs: 12000 }))

    act(() => { result.current.togglePlayPause() })
    expect(result.current.isExplicitlyPaused).toBe(true)

    act(() => { result.current.onInteractionStart() })
    act(() => { result.current.onInteractionEnd() })
    act(() => { setVisibility('hidden') })
    act(() => { setVisibility('visible') })
    act(() => { vi.advanceTimersByTime(36000) })

    expect(result.current.index).toBe(0)
    expect(result.current.isExplicitlyPaused).toBe(true)
  })

  it('pauses for hover/focus interaction and resumes when interaction ends', () => {
    const { result } = renderHook(() => useShowcaseSlideshow({ count: 3, intervalMs: 12000 }))

    act(() => { result.current.onInteractionStart() })
    act(() => { vi.advanceTimersByTime(24000) })
    expect(result.current.index).toBe(0)

    act(() => { result.current.onInteractionEnd() })
    act(() => { vi.advanceTimersByTime(12000) })
    expect(result.current.index).toBe(1)
  })
})

describe('useShowcaseSlideshow empty-page bound (#6869)', () => {
  const INTERVAL = 12000

  beforeEach(() => {
    vi.useFakeTimers()
    setVisibility('visible')
    mockMatchMedia(false)
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.unstubAllGlobals()
  })

  /**
   * No visible scene, no further page, and not single page: every interval
   * triggers exactly one restart, so the empty-page counter advances once per
   * tick and can be observed without a live query.
   */
  function paging(exhibition: number, restart: () => void): ShowcaseSlideshowPaging {
    return {
      hasMore: false,
      isLoading: false,
      isSinglePage: false,
      exhibition,
      loadMore: vi.fn(),
      restart,
    }
  }

  function tick(times = 1) {
    for (let i = 0; i < times; i += 1) {
      act(() => { vi.advanceTimersByTime(INTERVAL) })
    }
  }

  it('stops at the cap after consecutive empty pages', () => {
    const restart = vi.fn()
    const { result } = renderHook(() =>
      useShowcaseSlideshow({ count: 0, intervalMs: INTERVAL, paging: paging(1, restart) }),
    )

    tick(2)
    expect(restart).toHaveBeenCalledTimes(2)
    expect(result.current.stalled).toBe(false)

    tick(1)
    expect(restart).toHaveBeenCalledTimes(3)
    expect(result.current.stalled).toBe(true)

    tick(2)
    expect(restart).toHaveBeenCalledTimes(3)
  })

  it('resets the counter and terminal state when the exhibition changes', () => {
    const restart = vi.fn()
    const { result, rerender } = renderHook(
      ({ exhibition }: { exhibition: number }) =>
        useShowcaseSlideshow({ count: 0, intervalMs: INTERVAL, paging: paging(exhibition, restart) }),
      { initialProps: { exhibition: 1 } },
    )

    tick(3)
    expect(result.current.stalled).toBe(true)
    expect(restart).toHaveBeenCalledTimes(3)

    rerender({ exhibition: 2 })
    expect(result.current.stalled).toBe(false)

    // A fresh exhibition gets its own full budget, not the exhausted one's.
    tick(1)
    expect(restart).toHaveBeenCalledTimes(4)
    expect(result.current.stalled).toBe(false)
    tick(2)
    expect(restart).toHaveBeenCalledTimes(6)
    expect(result.current.stalled).toBe(true)
  })

  it('keeps the counter across a re-render of the same exhibition', () => {
    const restart = vi.fn()
    const { result, rerender } = renderHook(
      ({ exhibition }: { exhibition: number }) =>
        useShowcaseSlideshow({ count: 0, intervalMs: INTERVAL, paging: paging(exhibition, restart) }),
      { initialProps: { exhibition: 1 } },
    )

    tick(2)
    expect(restart).toHaveBeenCalledTimes(2)

    // An incidental re-render must not hand the same exhibition a new budget.
    rerender({ exhibition: 1 })

    tick(1)
    expect(restart).toHaveBeenCalledTimes(3)
    expect(result.current.stalled).toBe(true)
  })
})
