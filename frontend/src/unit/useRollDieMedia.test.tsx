/**
 * #6046 — presentation-only media state for Roll.
 *
 * The decorative cover flight and the settle signal must never change the
 * authoritative winner. These cases exercise every fallback at the DOM
 * boundary: reduced motion, a missing cover, a collapsed rectangle, absent
 * artwork and a rating-view transition.
 */
import { act, renderHook } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useRollDieMedia } from '../pages/RollPage/useRollDieMedia'
import { cast } from '../utils/cast'

interface CoverOptions {
  width?: number
  currentSrc?: string
  src?: string
}

function mountCover({ width = 40, currentSrc = '', src = '' }: CoverOptions = {}) {
  const cover = document.createElement('div')
  cover.setAttribute('data-roll-face', '')
  cover.setAttribute('data-roll-thread-id', '77')
  const image = document.createElement('img')
  image.className = 'roll-cover-art'
  if (src) image.setAttribute('src', src)
  cover.appendChild(image)
  cover.getBoundingClientRect = () =>
    cast<DOMRect>({ left: 10, top: 20, width, height: 30, right: 10 + width, bottom: 50 })
  if (currentSrc) {
    Object.defineProperty(image, 'currentSrc', { value: currentSrc, configurable: true })
  }
  document.body.appendChild(cover)
  return { cover, image }
}

function stubReducedMotion(matches: boolean) {
  vi.stubGlobal('matchMedia', vi.fn(() => cast<MediaQueryList>({ matches })))
}

afterEach(() => {
  vi.unstubAllGlobals()
  document.body.innerHTML = ''
})

describe('useRollDieMedia (#6046)', () => {
  it('reports reduced motion and skips the decorative cover flight', () => {
    stubReducedMotion(true)
    mountCover({ src: '/covers/77.jpg' })
    const { result } = renderHook(() => useRollDieMedia(false))

    expect(result.current.reducedMotion).toBe(true)
    expect(result.current.captureCoverFlight(77)).toBeNull()
  })

  it('skips the cover flight when matchMedia is unavailable', () => {
    vi.stubGlobal('matchMedia', undefined)
    mountCover({ src: '/covers/77.jpg' })
    const { result } = renderHook(() => useRollDieMedia(false))

    expect(result.current.reducedMotion).toBe(false)
    expect(result.current.captureCoverFlight(77)).toEqual({
      url: '/covers/77.jpg',
      rect: { left: 10, top: 20, width: 40, height: 30 },
    })
  })

  it('returns null when the cover card is absent', () => {
    stubReducedMotion(false)
    const { result } = renderHook(() => useRollDieMedia(false))

    expect(result.current.captureCoverFlight(77)).toBeNull()
  })

  it('returns null when the cover has collapsed to zero width', () => {
    stubReducedMotion(false)
    mountCover({ width: 0, src: '/covers/77.jpg' })
    const { result } = renderHook(() => useRollDieMedia(false))

    expect(result.current.captureCoverFlight(77)).toBeNull()
  })

  it('returns null when the cover has no artwork url', () => {
    stubReducedMotion(false)
    mountCover()
    const { result } = renderHook(() => useRollDieMedia(false))

    expect(result.current.captureCoverFlight(77)).toBeNull()
  })

  it('prefers the resolved currentSrc over the raw src attribute', () => {
    stubReducedMotion(false)
    mountCover({ currentSrc: '/covers/resolved.jpg', src: '/covers/raw.jpg' })
    const { result } = renderHook(() => useRollDieMedia(false))

    expect(result.current.captureCoverFlight(77)?.url).toBe('/covers/resolved.jpg')
  })

  it('enters and finishes the cover flight, and clears it outside the rating view', () => {
    stubReducedMotion(false)
    mountCover({ src: '/covers/77.jpg' })
    const { result, rerender } = renderHook(
      ({ isRatingView }: { isRatingView: boolean }) => useRollDieMedia(isRatingView),
      { initialProps: { isRatingView: true } },
    )

    act(() => { result.current.enterCoverFlight(77) })
    expect(result.current.coverFlight?.url).toBe('/covers/77.jpg')

    act(() => { result.current.finishCoverFlight() })
    expect(result.current.coverFlight).toBeNull()

    act(() => { result.current.enterCoverFlight(77) })
    rerender({ isRatingView: false })
    expect(result.current.coverFlight).toBeNull()
  })

  it('does not capture a flight when no thread is selected', () => {
    stubReducedMotion(false)
    mountCover({ src: '/covers/77.jpg' })
    const { result } = renderHook(() => useRollDieMedia(true))

    act(() => { result.current.enterCoverFlight(null) })
    expect(result.current.coverFlight).toBeNull()
  })

  it('mirrors the settled identity and clears it on reset', () => {
    stubReducedMotion(false)
    const { result } = renderHook(() => useRollDieMedia(false))

    expect(result.current.settleAttributes).toEqual({})

    act(() => { result.current.settleDie({ face: 4, issueId: null, threadId: null }) })
    expect(result.current.settleAttributes).toEqual({
      'data-roll-settled-face': 4,
      'data-roll-settled-issue-id': '',
      'data-roll-settled-thread-id': '',
    })

    act(() => { result.current.settleDie({ face: 2, issueId: 103, threadId: 903 }) })
    expect(result.current.settleAttributes).toEqual({
      'data-roll-settled-face': 2,
      'data-roll-settled-issue-id': '103',
      'data-roll-settled-thread-id': '903',
    })

    act(() => { result.current.resetSettleSignal() })
    expect(result.current.settleAttributes).toEqual({})
  })
})
