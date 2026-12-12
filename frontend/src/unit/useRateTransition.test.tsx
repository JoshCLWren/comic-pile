import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { DiceFaceArt } from '../components/diceTypes'
import {
  SETTLED_PRESENTATION_MS,
  useRateTransition,
} from '../pages/RollPage/useRateTransition'
import { COVER_CROSSFADE_MS } from '../pages/RollPage/rateTransition'

const dieRect = { left: 100, top: 200, width: 300, height: 300 }
const rateRect = { left: 0, top: 0, width: 900, height: 700 }
const identity = { face: 4, issueId: 404, threadId: 44 }
const faceArt: DiceFaceArt[] = [{ face: 4, issueId: 404, threadId: 44, coverUrl: 'https://covers.test/winner.jpg' }]
const pool = [{ id: 7, issue_id: 505 }, { id: 44, issue_id: 404 }]

function installGeometry() {
  const dieHost = document.createElement('div')
  dieHost.id = 'main-die-3d'
  dieHost.appendChild(document.createElement('canvas'))
  const art = document.createElement('div')
  art.className = 'roll-rate-art'
  document.body.append(dieHost, art)
  const canvas = dieHost.querySelector('canvas')!
  function asRect(left: number, top: number, width: number, height: number): DOMRect {
    // SAFETY: this literal supplies every DOMRect field the transition reads.
    return {
      left, top, width, height,
      right: left + width, bottom: top + height, x: left, y: top,
      toJSON: () => ({}),
    } as DOMRect
  }
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    if (this === canvas) return asRect(dieRect.left, dieRect.top, dieRect.width, dieRect.height)
    if (this === art) return asRect(rateRect.left, rateRect.top, rateRect.width, rateRect.height)
    return asRect(0, 0, 0, 0)
  })
  return { dieHost, art }
}

function setup(overrides: { reducedMotion?: boolean; art?: DiceFaceArt[]; entries?: typeof pool } = {}) {
  const onSettledEnter = vi.fn()
  const hook = renderHook(
    ({ isRatingView }: { isRatingView: boolean }) => useRateTransition({
      reducedMotion: overrides.reducedMotion ?? false,
      isRatingView,
      pool: overrides.entries ?? pool,
      faceArt: overrides.art ?? faceArt,
      onSettledEnter,
    }),
    { initialProps: { isRatingView: false } },
  )
  return { hook, onSettledEnter }
}

describe('Rate transition (#6031)', () => {
  beforeEach(() => {
    vi.useFakeTimers()
    installGeometry()
  })

  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
    document.body.innerHTML = ''
  })

  it('presents the settled face before entering Rate, exactly once per token', () => {
    const { hook, onSettledEnter } = setup()
    act(() => {
      hook.result.current.beginSettledPresentation(1, 4, identity)
      hook.result.current.beginSettledPresentation(1, 4, identity)
    })
    expect(hook.result.current.stage).toBe('settled')
    expect(hook.result.current.flight?.rect).toEqual(dieRect)
    expect(onSettledEnter).not.toHaveBeenCalled()

    act(() => { vi.advanceTimersByTime(SETTLED_PRESENTATION_MS) })
    expect(hook.result.current.stage).toBe('expanding')
    expect(onSettledEnter).toHaveBeenCalledTimes(1)
    expect(onSettledEnter).toHaveBeenCalledWith(1, 4)

    act(() => { hook.result.current.finishFlight() })
    expect(hook.result.current.stage).toBe('rating')
    expect(hook.result.current.flight).toBeNull()
  })

  it('skips the decorative flight for reduced motion and missing art', () => {
    const reduced = setup({ reducedMotion: true })
    act(() => { reduced.hook.result.current.beginSettledPresentation(2, 4, identity) })
    expect(reduced.onSettledEnter).toHaveBeenCalledWith(2, 4)
    expect(reduced.hook.result.current.flight).toBeNull()

    const missing = setup({ art: [{ face: 4, issueId: 404, threadId: 44, coverUrl: null }] })
    act(() => { missing.hook.result.current.beginSettledPresentation(3, 4, identity) })
    expect(missing.onSettledEnter).toHaveBeenCalledWith(3, 4)
    expect(missing.hook.result.current.flight).toBeNull()
  })

  it('reverses toward the exact face that is still in the refreshed pool', () => {
    const { hook, onSettledEnter } = setup()
    act(() => {
      hook.result.current.beginSettledPresentation(4, 4, identity)
      vi.advanceTimersByTime(SETTLED_PRESENTATION_MS)
      hook.result.current.finishFlight()
    })
    expect(onSettledEnter).toHaveBeenCalledTimes(1)
    act(() => { hook.result.current.noteRatingExit(identity) })
    hook.rerender({ isRatingView: true })
    hook.rerender({ isRatingView: false })

    expect(hook.result.current.stage).toBe('reversing')
    expect(hook.result.current.reverseTargetFace).toBe(2)
    act(() => { vi.advanceTimersByTime(20) })
    expect(hook.result.current.reverseFlight?.targetRect).toEqual(dieRect)
    act(() => { hook.result.current.finishReverse() })
    expect(hook.result.current.stage).toBe('idle')
    expect(hook.result.current.reverseTargetFace).toBeNull()
  })

  it('returns directly when the winner left the authoritative pool', () => {
    const { hook } = setup({ entries: [] })
    act(() => {
      hook.result.current.beginSettledPresentation(6, 4, identity)
      vi.advanceTimersByTime(SETTLED_PRESENTATION_MS)
      hook.result.current.finishFlight()
    })
    act(() => { hook.result.current.noteRatingExit(identity) })
    hook.rerender({ isRatingView: true })
    hook.rerender({ isRatingView: false })
    // No face to animate toward: no fade, no reverse flight, no timer.
    expect(hook.result.current.stage).toBe('idle')
    expect(hook.result.current.reverseFlight).toBeNull()
    expect(hook.result.current.reverseTargetFace).toBeNull()
  })

  it('keeps the medium cover until the original decodes, then retires it', () => {
    const { hook } = setup()
    act(() => { hook.result.current.beginSettledPresentation(7, 4, identity) })
    expect(hook.result.current.warmCover).toBe('https://covers.test/winner.jpg')
    expect(hook.result.current.originalReady).toBe(false)

    act(() => { hook.result.current.markOriginalReady() })
    expect(hook.result.current.originalReady).toBe(true)
    // Still painted during the opacity-only crossfade.
    expect(hook.result.current.warmCover).toBe('https://covers.test/winner.jpg')

    act(() => { vi.advanceTimersByTime(COVER_CROSSFADE_MS) })
    expect(hook.result.current.warmCover).toBeNull()
  })

  it('presents the original when decode throws synchronously', () => {
    const { hook } = setup()
    act(() => { hook.result.current.beginSettledPresentation(10, 4, identity) })
    const img = {
      decode: () => { throw new TypeError('decode is not supported') },
    } as unknown as HTMLImageElement
    act(() => { hook.result.current.markOriginalReady(img) })
    expect(hook.result.current.originalReady).toBe(true)
    act(() => { vi.advanceTimersByTime(COVER_CROSSFADE_MS) })
    expect(hook.result.current.warmCover).toBeNull()
  })

  it('keeps warm art when the original never becomes ready', () => {
    const { hook } = setup()
    act(() => { hook.result.current.beginSettledPresentation(8, 4, identity) })
    act(() => { vi.advanceTimersByTime(5000) })
    expect(hook.result.current.warmCover).toBe('https://covers.test/winner.jpg')
    expect(hook.result.current.originalReady).toBe(false)
  })

  it('keeps the settle handoff alive across a resize', () => {
    const { hook, onSettledEnter } = setup()
    act(() => { hook.result.current.beginSettledPresentation(5, 4, identity) })
    act(() => { window.dispatchEvent(new Event('resize')) })
    expect(hook.result.current.stage).toBe('settled')
    act(() => { vi.advanceTimersByTime(SETTLED_PRESENTATION_MS) })
    expect(onSettledEnter).toHaveBeenCalledTimes(1)
  })

  it('cancels a reverse flight on resize', () => {
    const { hook } = setup()
    act(() => {
      hook.result.current.beginSettledPresentation(9, 4, identity)
      vi.advanceTimersByTime(SETTLED_PRESENTATION_MS)
      hook.result.current.finishFlight()
    })
    act(() => { hook.result.current.noteRatingExit(identity) })
    hook.rerender({ isRatingView: true })
    hook.rerender({ isRatingView: false })
    act(() => { vi.advanceTimersByTime(20) })
    expect(hook.result.current.stage).toBe('reversing')
    act(() => { window.dispatchEvent(new Event('resize')) })
    expect(hook.result.current.stage).toBe('idle')
    expect(hook.result.current.reverseFlight).toBeNull()
  })
})
