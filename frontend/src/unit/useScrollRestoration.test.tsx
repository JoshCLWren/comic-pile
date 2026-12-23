import { act, render } from '../test/renderWithQueryClient'
import { MemoryRouter, Route, Routes, useNavigate, useLocation } from 'react-router-dom'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useScrollRestoration } from '../hooks/useScrollRestoration'

function TestScreen() {
  useScrollRestoration()
  const navigate = useNavigate()
  const location = useLocation()
  return (
    <div data-testid="screen">
      {location.pathname === '/thread/1' && (
        <button type="button" onClick={() => navigate('/queue')}>Return to queue</button>
      )}
      {location.pathname === '/queue' && <button type="button" data-queue-thread-title="1">Thread 1</button>}
    </div>
  )
}

function renderAt(pathname: string) {
  return render(
    <MemoryRouter initialEntries={[pathname]}>
      <Routes>
        <Route path="*" element={<TestScreen />} />
      </Routes>
    </MemoryRouter>,
  )
}

const SCROLL_KEY = 'comic-pile:scroll-positions'

describe('useScrollRestoration', () => {
  let scrollTo: ReturnType<typeof vi.spyOn>

  beforeEach(() => {
    scrollTo = vi.spyOn(window, 'scrollTo').mockImplementation(() => undefined)
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
      cb(0)
      return 0
    })
    vi.stubGlobal('cancelAnimationFrame', () => undefined)
    sessionStorage.clear()
  })

  afterEach(() => {
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
    sessionStorage.clear()
    document
      .querySelectorAll('[data-scroll-anchor]')
      .forEach((element) => element.remove())
  })

  it('restores the saved scroll position for a screen on return', async () => {
    sessionStorage.setItem(SCROLL_KEY, JSON.stringify({ '/': 240 }))
    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })
    expect(scrollTo).toHaveBeenCalledWith(0, 240)
  })

  it('restores the queue position and focus after an in-app thread return', async () => {
    sessionStorage.setItem(SCROLL_KEY, JSON.stringify({ '/queue': 240 }))
    sessionStorage.setItem('comic-pile:queue-focus-thread', '1')
    renderAt('/thread/1')

    await act(async () => {
      await Promise.resolve()
      const returnLink = document.querySelector<HTMLButtonElement>('button')
      returnLink?.click()
      await Promise.resolve()
    })

    expect(scrollTo).toHaveBeenCalledWith(0, 240)
    expect(document.querySelector('[data-queue-thread-title="1"]')).toHaveFocus()
  })

  it('restores into the #root page scroller when the app shell owns scrolling', async () => {
    // The production shell scrolls `#root`, not the window. A reload must
    // restore that element or the Queue returns to the top despite a saved
    // anchor (#6346).
    const root = document.createElement('div')
    root.id = 'root'
    document.body.appendChild(root)
    sessionStorage.setItem(SCROLL_KEY, JSON.stringify({ '/': 260 }))

    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })

    expect(root.scrollTop).toBe(260)
    expect(scrollTo).not.toHaveBeenCalled()
    root.remove()
  })

  it('starts a new screen at the top when nothing is saved', async () => {
    renderAt('/queue')
    await act(async () => {
      await Promise.resolve()
    })
    expect(scrollTo).toHaveBeenCalledWith(0, 0)
  })

  it('captures the live scroll position as the user scrolls', async () => {
    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })

    const scrollGetter = vi.spyOn(window, 'scrollY', 'get').mockReturnValue(512)
    await act(async () => {
      window.dispatchEvent(new Event('scroll'))
      await Promise.resolve()
    })
    scrollGetter.mockRestore()

    const store = JSON.parse(sessionStorage.getItem(SCROLL_KEY) ?? '{}')
    expect(store['/'].y).toBe(512)
  })

  it('captures rendered row anchors alongside the raw offset', async () => {
    const anchor = document.createElement('div')
    anchor.setAttribute('data-scroll-anchor', 'thread-9')
    document.body.appendChild(anchor)
    // SAFETY: the hook reads only `top` from this rect, which the stub supplies.
    vi.spyOn(anchor, 'getBoundingClientRect').mockReturnValue({
      top: 64,
    } as DOMRect)
    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })

    const scrollGetter = vi.spyOn(window, 'scrollY', 'get').mockReturnValue(300)
    await act(async () => {
      window.dispatchEvent(new Event('scroll'))
      await Promise.resolve()
    })
    scrollGetter.mockRestore()

    const store = JSON.parse(sessionStorage.getItem(SCROLL_KEY) ?? '{}')
    expect(store['/'].anchors).toEqual([{ id: 'thread-9', top: 64 }])
  })

  it('restores the same anchor instead of the raw offset when a row still exists', async () => {
    // A repaired row above the fold disappears while the reader is away. The
    // saved anchor keeps the same comic at the same visual offset instead of
    // letting the raw offset land on a different row.
    const anchor = document.createElement('div')
    anchor.setAttribute('data-scroll-anchor', 'thread-9')
    document.body.appendChild(anchor)
    // SAFETY: the hook reads only `top` from this rect, which the stub supplies.
    vi.spyOn(anchor, 'getBoundingClientRect').mockReturnValue({
      top: 40,
    } as DOMRect)
    vi.spyOn(window, 'scrollY', 'get').mockReturnValue(200)
    sessionStorage.setItem(
      SCROLL_KEY,
      JSON.stringify({ '/': { y: 400, anchors: [{ id: 'thread-9', top: 100 }] } }),
    )

    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })

    // 200 (document offset) + 40 (row offset in viewport) - 100 (saved offset)
    expect(scrollTo).toHaveBeenCalledWith(0, 140)
  })

  it('falls back to the saved offset when no saved anchor survives', async () => {
    sessionStorage.setItem(
      SCROLL_KEY,
      JSON.stringify({ '/': { y: 240, anchors: [{ id: 'thread-gone', top: 100 }] } }),
    )

    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })

    expect(scrollTo).toHaveBeenCalledWith(0, 240)
  })

  it('re-resolves the anchor after deferred rows render instead of re-applying a stale offset', async () => {
    // Cold cache: no anchor exists on the first pass, so restoration falls back
    // to the raw offset. Deferred Queue rows mount during the settle window;
    // every reapply must resolve the surviving anchor again, otherwise a
    // repaired row disappearing can skip results instead of holding place.
    const frames: FrameRequestCallback[] = []
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
      frames.push(cb)
      return frames.length
    })
    vi.spyOn(window, 'scrollY', 'get').mockReturnValue(200)
    sessionStorage.setItem(
      SCROLL_KEY,
      JSON.stringify({ '/': { y: 400, anchors: [{ id: 'thread-9', top: 100 }] } }),
    )

    renderAt('/')
    await act(async () => {
      frames.shift()?.(0)
    })
    expect(scrollTo).toHaveBeenCalledWith(0, 400)

    const anchor = document.createElement('div')
    anchor.setAttribute('data-scroll-anchor', 'thread-9')
    document.body.appendChild(anchor)
    // SAFETY: the hook reads only `top` from this rect, which the stub supplies.
    vi.spyOn(anchor, 'getBoundingClientRect').mockReturnValue({ top: 40 } as DOMRect)

    await act(async () => {
      while (frames.length > 0) {
        frames.shift()?.(0)
      }
    })

    const calls = scrollTo.mock.calls
    expect(calls[calls.length - 1]).toEqual([0, 140])
  })

  it('persists the position across a reload so the user returns to the same place', async () => {
    sessionStorage.setItem(SCROLL_KEY, JSON.stringify({ '/': 120 }))
    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })
    expect(scrollTo).toHaveBeenCalledWith(0, 120)
  })

  it('re-applies the saved position after deferred content settles without a fixed timeout', async () => {
    // Deferred data renders grow the page after the first restore pass, which
    // the browser may have clamped. The settle contract must re-apply the
    // saved offset once layout stabilizes — driven by layout frames, not by
    // waiting out a guessed delay.
    sessionStorage.setItem(SCROLL_KEY, JSON.stringify({ '/': 240 }))
    const heights = [800, 1600, 1600, 1600, 1600, 1600]
    Object.defineProperty(document.documentElement, 'scrollHeight', {
      configurable: true,
      get: () => heights.shift() ?? 1600,
    })

    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })
    // Restore the original descriptor so subsequent tests are unaffected.
    Reflect.deleteProperty(document.documentElement, 'scrollHeight')

    expect(scrollTo).toHaveBeenCalledWith(0, 240)
    // Initial restore plus at least one re-apply once deferred layout grew.
    expect(scrollTo.mock.calls.length).toBeGreaterThan(1)
    for (const call of scrollTo.mock.calls) {
      expect(call).toEqual([0, 240])
    }
  })

  it('leaves the viewport alone once the user scrolls during the settle window', async () => {
    // Queue layout frames manually so a user gesture can land mid-settle.
    // Without cancellation every frame would re-apply (jsdom scrollY never
    // reaches the target); the wheel gesture must end the watch instead.
    const frames: FrameRequestCallback[] = []
    vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => {
      frames.push(cb)
      return frames.length
    })
    sessionStorage.setItem(SCROLL_KEY, JSON.stringify({ '/': 240 }))
    renderAt('/')
    await act(async () => {
      frames.shift()?.(0)
    })
    expect(scrollTo).toHaveBeenCalledWith(0, 240)
    const callsAfterFirstRestore = scrollTo.mock.calls.length

    await act(async () => {
      window.dispatchEvent(new Event('wheel'))
    })
    await act(async () => {
      while (frames.length > 0) {
        frames.shift()?.(0)
      }
    })

    // The initial restore still applies; the settle watch ends on the user
    // gesture instead of re-applying over an intentional scroll.
    expect(scrollTo.mock.calls.length).toBe(callsAfterFirstRestore)
  })

  it('ignores a malformed persisted payload instead of failing restoration', async () => {
    sessionStorage.setItem(SCROLL_KEY, '{not json')
    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })

    expect(scrollTo).toHaveBeenCalledWith(0, 0)
  })

  it('drops invalid stored positions and anchor entries at the storage boundary', async () => {
    sessionStorage.setItem(
      SCROLL_KEY,
      JSON.stringify({
        '/': {
          y: 120,
          anchors: [null, { id: 5, top: 10 }, { id: '', top: 5 }, { id: 'thread-kept', top: 40 }],
        },
        '/no-number': { y: 'not-a-number' },
        '/legacy-string': 'invalid',
      }),
    )

    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })

    // The unrendered anchor falls back to the saved offset rather than the
    // empty-id entry, and the sibling invalid paths never reach restoration.
    expect(scrollTo).toHaveBeenCalledWith(0, 120)
  })

  it('treats a non-object store as empty', async () => {
    sessionStorage.setItem(SCROLL_KEY, JSON.stringify([1, 2]))
    renderAt('/')
    await act(async () => {
      await Promise.resolve()
    })

    expect(scrollTo).toHaveBeenCalledWith(0, 0)
  })
})
