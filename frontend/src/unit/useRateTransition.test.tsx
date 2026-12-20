import { act, renderHook } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { DiceFaceArt } from '../components/diceTypes'
import {
  SETTLED_PRESENTATION_MS,
  useRateTransition,
} from '../pages/RollPage/useRateTransition'
import { COVER_CROSSFADE_MS } from '../pages/RollPage/rateTransition'
import { getCoverImage, resetCoverImageCacheForTests } from '../utils/coverImageSource'

const dieRect = { left: 100, top: 200, width: 300, height: 300 }
const rateRect = { left: 0, top: 0, width: 900, height: 700 }
const identity = { face: 4, issueId: 404, threadId: 44 }
const mediumCover = 'https://covers.test/winner.jpg'
const paintedCover = 'https://covers.test/winner-small.jpg'
const faceArt: DiceFaceArt[] = [{ face: 4, issueId: 404, threadId: 44, coverUrl: mediumCover }]
const pool = [{ id: 7, issue_id: 505 }, { id: 44, issue_id: 404 }]

function asRect(left: number, top: number, width: number, height: number): DOMRect {
  // SAFETY: this literal supplies every DOMRect field the transition reads.
  return {
    left, top, width, height,
    right: left + width, bottom: top + height, x: left, y: top,
    toJSON: () => ({}),
  } as DOMRect
}

let geometry: ReturnType<typeof installGeometry>

function installGeometry(faces: number[] = [2, 4]) {
  const dieHost = document.createElement('div')
  dieHost.id = 'main-die-3d'
  const canvas = document.createElement('canvas')
  dieHost.appendChild(canvas)
  const artLayer = document.createElement('div')
  artLayer.className = 'dice-art-layer'
  const faceImages = new Map<number, HTMLImageElement>()
  for (const face of faces) {
    const image = document.createElement('img')
    image.dataset.dieFace = String(face)
    image.src = paintedCover
    Object.defineProperty(image, 'complete', { configurable: true, value: true })
    Object.defineProperty(image, 'naturalWidth', { configurable: true, value: 120 })
    artLayer.appendChild(image)
    faceImages.set(face, image)
  }
  dieHost.appendChild(artLayer)
  const art = document.createElement('div')
  art.className = 'roll-rate-art'
  document.body.append(dieHost, art)
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
    if (this === canvas) return asRect(dieRect.left, dieRect.top, dieRect.width, dieRect.height)
    if (this === art) return asRect(rateRect.left, rateRect.top, rateRect.width, rateRect.height)
    if (this instanceof HTMLImageElement) {
      return asRect(dieRect.left, dieRect.top, dieRect.width, dieRect.height)
    }
    return asRect(0, 0, 0, 0)
  })
  return { dieHost, art, faceImages }
}

/** Make the shared cover-cache entry for `url` look already loaded. */
function markCoverReady(url: string) {
  const image = getCoverImage(url)
  if (image == null) throw new Error('cover cache is unavailable')
  Object.defineProperty(image, 'complete', { configurable: true, value: true })
  Object.defineProperty(image, 'naturalWidth', { configurable: true, value: 300 })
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
    resetCoverImageCacheForTests()
    geometry = installGeometry()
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

  it('skips the decorative flight for reduced motion but keeps the settled pause (#7388)', () => {
    const reduced = setup({ reducedMotion: true })
    act(() => { reduced.hook.result.current.beginSettledPresentation(2, 4, identity) })
    expect(reduced.onSettledEnter).not.toHaveBeenCalled()
    expect(reduced.hook.result.current.stage).toBe('settled')
    expect(reduced.hook.result.current.flight).toBeNull()

    act(() => { vi.advanceTimersByTime(SETTLED_PRESENTATION_MS) })
    expect(reduced.onSettledEnter).toHaveBeenCalledWith(2, 4)
    expect(reduced.hook.result.current.stage).toBe('rating')
    expect(reduced.hook.result.current.flight).toBeNull()
  })

  it('skips the decorative flight when cover art is missing but keeps the settled pause (#7388)', () => {
    const missing = setup({ art: [{ face: 4, issueId: 404, threadId: 44, coverUrl: null }] })
    // No painted face image and no cover art, but the die canvas is visible:
    // the settled face is still readable, so hold the pause without a flight.
    geometry.faceImages.get(4)?.remove()
    act(() => { missing.hook.result.current.beginSettledPresentation(3, 4, identity) })
    expect(missing.onSettledEnter).not.toHaveBeenCalled()
    expect(missing.hook.result.current.stage).toBe('settled')
    expect(missing.hook.result.current.flight).toBeNull()

    act(() => { vi.advanceTimersByTime(SETTLED_PRESENTATION_MS) })
    expect(missing.onSettledEnter).toHaveBeenCalledWith(3, 4)
    expect(missing.hook.result.current.stage).toBe('rating')
  })

  it('enters Rate directly when the projected face is hidden', () => {
    const { hook, onSettledEnter } = setup()
    const faceImage = geometry.faceImages.get(4)
    if (faceImage == null) throw new Error('missing face image')
    faceImage.style.visibility = 'hidden'
    act(() => { hook.result.current.beginSettledPresentation(11, 4, identity) })
    expect(onSettledEnter).toHaveBeenCalledWith(11, 4)
    expect(hook.result.current.flight).toBeNull()
    expect(hook.result.current.stage).toBe('rating')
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

  it('returns directly when the refreshed face never becomes visible', () => {
    const { hook } = setup()
    act(() => {
      hook.result.current.beginSettledPresentation(18, 4, identity)
      vi.advanceTimersByTime(SETTLED_PRESENTATION_MS)
      hook.result.current.finishFlight()
    })
    const targetFace = geometry.faceImages.get(2)
    if (targetFace == null) throw new Error('missing target face')
    targetFace.style.visibility = 'hidden'
    act(() => { hook.result.current.noteRatingExit(identity) })
    hook.rerender({ isRatingView: true })
    hook.rerender({ isRatingView: false })
    expect(hook.result.current.stage).toBe('reversing')
    // The bounded frame wait gives up and returns directly instead of fading.
    act(() => { vi.advanceTimersByTime(20 * 14) })
    expect(hook.result.current.stage).toBe('idle')
    expect(hook.result.current.reverseFlight).toBeNull()
    expect(hook.result.current.reverseTargetFace).toBeNull()
  })

  it('returns directly when the thread survives but advanced to a different issue', () => {
    const { hook } = setup({ entries: [{ id: 44, issue_id: 999 }] })
    act(() => {
      hook.result.current.beginSettledPresentation(12, 4, identity)
      vi.advanceTimersByTime(SETTLED_PRESENTATION_MS)
      hook.result.current.finishFlight()
    })
    act(() => { hook.result.current.noteRatingExit(identity) })
    hook.rerender({ isRatingView: true })
    hook.rerender({ isRatingView: false })
    expect(hook.result.current.stage).toBe('idle')
    expect(hook.result.current.reverseFlight).toBeNull()
    expect(hook.result.current.reverseTargetFace).toBeNull()
  })

  it('keeps the medium cover until the original decodes, then retires it', () => {
    markCoverReady(mediumCover)
    const { hook } = setup()
    act(() => { hook.result.current.beginSettledPresentation(7, 4, identity) })
    expect(hook.result.current.warmCover).toBe(mediumCover)
    expect(hook.result.current.originalReady).toBe(false)

    act(() => { hook.result.current.markOriginalReady() })
    expect(hook.result.current.originalReady).toBe(true)
    // Still painted during the opacity-only crossfade.
    expect(hook.result.current.warmCover).toBe(mediumCover)

    act(() => { vi.advanceTimersByTime(COVER_CROSSFADE_MS) })
    expect(hook.result.current.warmCover).toBeNull()
  })

  it('keeps the already-painted face art while the medium cover is not ready', () => {
    const { hook } = setup()
    act(() => { hook.result.current.beginSettledPresentation(13, 4, identity) })
    // The medium URL is only a request; the compact face image is what painted.
    expect(hook.result.current.warmCover).toBe(paintedCover)
  })

  it('upgrades to the medium cover once it loaded and decoded', async () => {
    const { hook } = setup()
    act(() => { hook.result.current.beginSettledPresentation(14, 4, identity) })
    expect(hook.result.current.warmCover).toBe(paintedCover)

    const medium = getCoverImage(mediumCover)
    if (medium == null) throw new Error('medium cover was not requested')
    Object.defineProperty(medium, 'naturalWidth', { configurable: true, value: 300 })
    await act(async () => {
      medium.dispatchEvent(new Event('load'))
      await Promise.resolve()
      await Promise.resolve()
    })
    expect(hook.result.current.warmCover).toBe(mediumCover)
  })

  it('keeps warm art when the original decode rejects', async () => {
    markCoverReady(mediumCover)
    const { hook } = setup()
    act(() => { hook.result.current.beginSettledPresentation(15, 4, identity) })
    const img = document.createElement('img')
    img.decode = () => Promise.reject(new Error('cannot decode'))
    await act(async () => {
      hook.result.current.markOriginalReady(img)
      await Promise.resolve()
    })
    expect(hook.result.current.originalReady).toBe(false)
    expect(hook.result.current.warmCover).toBe(mediumCover)
  })

  it('keeps the warm cover when decode throws synchronously', () => {
    markCoverReady(mediumCover)
    const { hook } = setup()
    act(() => { hook.result.current.beginSettledPresentation(10, 4, identity) })
    const img = document.createElement('img')
    img.decode = () => { throw new TypeError('decode is not supported') }
    act(() => { hook.result.current.markOriginalReady(img) })
    expect(hook.result.current.originalReady).toBe(false)
    expect(hook.result.current.warmCover).toBe(mediumCover)
  })

  it('ignores a decode completion from a previous transition', async () => {
    markCoverReady(mediumCover)
    let resolveDecode: (() => void) | null = null
    const img = document.createElement('img')
    img.decode = () => new Promise<void>((resolve) => { resolveDecode = resolve })
    const { hook } = setup()
    act(() => { hook.result.current.beginSettledPresentation(16, 4, identity) })
    act(() => { hook.result.current.markOriginalReady(img) })
    // A new settle owns the surface before the old decode finishes.
    act(() => { hook.result.current.beginSettledPresentation(17, 4, identity) })
    await act(async () => {
      resolveDecode?.()
      await Promise.resolve()
    })
    expect(hook.result.current.originalReady).toBe(false)
    expect(hook.result.current.warmCover).toBe(mediumCover)
  })

  it('keeps warm art when the original never becomes ready', () => {
    const { hook } = setup()
    act(() => { hook.result.current.beginSettledPresentation(8, 4, identity) })
    act(() => { vi.advanceTimersByTime(5000) })
    expect(hook.result.current.warmCover).toBe(paintedCover)
    expect(hook.result.current.originalReady).toBe(false)
  })

  it('seeds the warm cover from the hero variant the die already decoded (#7087)', () => {
    // The die paints scale_large; its load is remembered in the shared cache.
    // Settling must reuse that exact hero URL as warm art — no medium downgrade
    // and no second request for art already on screen.
    const heroCover = 'https://comicvine.gamespot.com/a/uploads/scale_large/9/99999/winner-cover.jpg'
    const heroFaceArt: DiceFaceArt[] = [{
      face: 4,
      issueId: 404,
      threadId: 44,
      coverUrl: 'https://comicvine.gamespot.com/a/uploads/scale_small/9/99999/winner-cover.jpg',
    }]
    markCoverReady(heroCover)
    const { hook } = setup({ art: heroFaceArt })
    act(() => { hook.result.current.beginSettledPresentation(19, 4, identity) })
    expect(hook.result.current.warmCover).toBe(heroCover)
    expect(hook.result.current.flight?.url).toBe(heroCover)
    expect(hook.result.current.warmCover).not.toContain('/scale_medium/')
    expect(hook.result.current.warmCover).not.toContain('/scale_small/')
  })

  it('carries the painted featured fallback into Rate without retrying its missing hero', () => {
    const featured = 'https://comicvine.gamespot.com/a/uploads/scale_medium/7/72524/5331596-5980831526-RCO00.jpg'
    const hero = featured.replace('scale_medium', 'scale_large')
    const image = geometry.faceImages.get(4)
    if (!image) throw new Error('Missing face image')
    image.src = featured
    const requests = vi.spyOn(HTMLImageElement.prototype, 'src', 'set')
    const { hook } = setup({ art: [{ face: 4, issueId: 404, threadId: 44, coverUrl: featured }] })
    act(() => { hook.result.current.beginSettledPresentation(19, 4, identity) })
    expect(hook.result.current.warmCover).toBe(featured)
    expect(hook.result.current.flight?.url).toBe(featured)
    expect(requests).not.toHaveBeenCalledWith(hero)
  })

  it('upgrades a medium stand-in to the hero once the pending hero decodes (STEER-33)', async () => {
    const featured = 'https://comicvine.gamespot.com/a/uploads/scale_medium/7/72524/5331596-5980831526-RCO00.jpg'
    const hero = featured.replace('scale_medium', 'scale_large')
    const image = geometry.faceImages.get(4)
    if (!image) throw new Error('Missing face image')
    image.src = featured
    // The die face still waits for its hero, so the medium cover is a stand-in.
    image.dataset.heroState = 'pending'
    const { hook } = setup({ art: [{ face: 4, issueId: 404, threadId: 44, coverUrl: featured }] })
    act(() => { hook.result.current.beginSettledPresentation(20, 4, identity) })
    expect(hook.result.current.warmCover).toBe(featured)

    const heroImage = getCoverImage(hero)
    if (heroImage == null) throw new Error('hero cover was not requested')
    Object.defineProperty(heroImage, 'naturalWidth', { configurable: true, value: 300 })
    await act(async () => {
      heroImage.dispatchEvent(new Event('load'))
      await Promise.resolve()
      await Promise.resolve()
    })
    expect(hook.result.current.warmCover).toBe(hero)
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
