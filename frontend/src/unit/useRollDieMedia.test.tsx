/**
 * #6046 — presentation-only media state for Roll.
 *
 * `useRollDieMedia` now owns the durable settle signal and the single
 * reduced-motion decision. The decorative cover flights moved to
 * `useRateTransition` and are covered by its unit and Chromium specs; these
 * cases keep the remaining contract and its DOM-boundary fallbacks tested.
 */
import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { useRollDieMedia } from '../pages/RollPage/useRollDieMedia'
import { cast } from '../utils/cast'

function stubReducedMotion(matches: boolean) {
  vi.stubGlobal('matchMedia', vi.fn(() => cast<MediaQueryList>({ matches })))
}

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('useRollDieMedia (#6046)', () => {
  it('reports the browser reduced-motion preference', () => {
    stubReducedMotion(true)
    const { result } = renderHook(() => useRollDieMedia())

    expect(result.current.reducedMotion).toBe(true)
  })

  it('treats a missing matchMedia as no reduced-motion preference', () => {
    vi.stubGlobal('matchMedia', undefined)
    const { result } = renderHook(() => useRollDieMedia())

    expect(result.current.reducedMotion).toBe(false)
  })

  it('mirrors the authoritative settled face and resets it on demand', () => {
    const { result } = renderHook(() => useRollDieMedia())

    expect(result.current.settleSignal).toBeNull()
    act(() => {
      result.current.settleDie({ face: 3, issueId: 101, threadId: 7 })
    })
    expect(result.current.settleSignal).toEqual({ face: 3, issueId: 101, threadId: 7 })
    act(() => {
      result.current.resetSettleSignal()
    })
    expect(result.current.settleSignal).toBeNull()
  })
})
