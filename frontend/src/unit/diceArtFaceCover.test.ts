import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { HERO_STAND_IN_DELAY_MS, loadFaceCover } from '../components/diceArtFaceCover'
import { getCoverImage, preloadCoverImage, resetCoverImageCacheForTests } from '../utils/coverImageSource'

const HERO = 'https://comicvine.gamespot.com/a/uploads/scale_large/9/99/face.jpg'
const MEDIUM = 'https://comicvine.gamespot.com/a/uploads/scale_medium/9/99/face.jpg'

/** Every `src` assignment, with the element it went to. */
const assigns: Array<{ element: HTMLImageElement; src: string }> = []
const originalSrc = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, 'src')!

/** The one element that requests the hero: the shared cover cache entry. */
function sharedHero(): HTMLImageElement {
  const requests = assigns.filter((entry) => entry.src === HERO && entry.element !== display)
  expect(requests).toHaveLength(1)
  return requests[0].element
}

/** Finish the shared hero load, then let the face react to it. */
async function settleHero(outcome: 'load' | 'error'): Promise<void> {
  const hero = sharedHero()
  if (outcome === 'load') Object.defineProperty(hero, 'naturalWidth', { configurable: true, value: 400 })
  hero.dispatchEvent(new Event(outcome))
  await Promise.resolve()
  await Promise.resolve()
}

let display: HTMLImageElement

describe('loadFaceCover', () => {
  let onFail: ReturnType<typeof vi.fn<() => void>>

  beforeEach(() => {
    vi.useFakeTimers()
    resetCoverImageCacheForTests()
    assigns.length = 0
    Object.defineProperty(HTMLImageElement.prototype, 'src', {
      configurable: true,
      get() { return originalSrc.get?.call(this) ?? '' },
      set(value: string) {
        assigns.push({ element: this, src: value })
        originalSrc.set?.call(this, value)
      },
    })
    display = document.createElement('img')
    onFail = vi.fn<() => void>()
  })

  afterEach(() => {
    Object.defineProperty(HTMLImageElement.prototype, 'src', originalSrc)
    vi.useRealTimers()
  })

  it('paints a fast hero alone, from one shared request and no medium request', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    expect(display.getAttribute('src')).toBeNull()
    expect(getCoverImage(HERO)).toBe(sharedHero())
    await settleHero('load')
    expect(display.src).toBe(HERO)
    display.dispatchEvent(new Event('load'))
    await load.settled
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS * 2)
    expect(display.dataset.state).toBe('loaded')
    expect(display.dataset.heroState).toBe('loaded')
    expect(assigns.map((entry) => entry.src)).toEqual([HERO, HERO])
  })

  it('carries the winning face priority on the shared hero request', () => {
    display.fetchPriority = 'high'
    loadFaceCover(display, HERO, MEDIUM, onFail)
    expect(sharedHero().fetchPriority).toBe('high')
  })

  it('shares one hero request with the Rate upgrade preload (STEER-34)', async () => {
    loadFaceCover(display, HERO, MEDIUM, onFail)
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS)
    const rateWaits = preloadCoverImage(HERO)
    expect(getCoverImage(HERO)).toBe(sharedHero())
    await settleHero('load')
    await rateWaits
    expect(assigns.filter((entry) => entry.src === HERO && entry.element !== display)).toHaveLength(1)
  })

  it('paints the medium stand-in while the hero is pending, then switches to the hero in place', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS - 1)
    expect(display.getAttribute('src')).toBeNull()
    vi.advanceTimersByTime(1)
    expect(display.src).toBe(MEDIUM)
    display.dispatchEvent(new Event('load'))
    await load.settled
    expect(display.dataset.state).toBe('loaded')
    expect(display.dataset.heroState).toBe('pending')

    await settleHero('load')
    expect(display.src).toBe(HERO)
    display.dispatchEvent(new Event('load'))
    expect(display.dataset.state).toBe('loaded')
    expect(display.dataset.heroState).toBe('loaded')
    expect(onFail).not.toHaveBeenCalled()
  })

  it('shows the medium fallback when the hero fails before the grace period', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    await settleHero('error')
    expect(display.src).toBe(MEDIUM)
    expect(display.dataset.heroState).toBe('failed')
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS * 2)
    expect(assigns.map((entry) => entry.src)).toEqual([HERO, MEDIUM])

    display.dispatchEvent(new Event('load'))
    await load.settled
    expect(display.dataset.state).toBe('loaded')
    expect(display.src).toBe(MEDIUM)
  })

  it('keeps the stand-in, with no hero retry, when the pending hero then fails', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS)
    display.dispatchEvent(new Event('load'))
    await load.settled
    await settleHero('error')
    expect(display.src).toBe(MEDIUM)
    expect(display.dataset.state).toBe('loaded')
    expect(display.dataset.heroState).toBe('failed')
    expect(assigns.map((entry) => entry.src)).toEqual([HERO, MEDIUM])
    expect(onFail).not.toHaveBeenCalled()
  })

  it('waits for a pending hero when the stand-in fails, and removes the face only when both fail', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS)
    display.dispatchEvent(new Event('error'))
    expect(onFail).not.toHaveBeenCalled()
    expect(display.dataset.state).toBe('loading')

    await settleHero('error')
    await load.settled
    expect(onFail).toHaveBeenCalledTimes(1)
    expect(display.dataset.state).toBe('error')
  })

  it('shows an already loaded hero at once, with no new request', () => {
    const cached = getCoverImage(HERO)
    if (cached == null) throw new Error('No shared hero')
    Object.defineProperty(cached, 'complete', { configurable: true, value: true })
    Object.defineProperty(cached, 'naturalWidth', { configurable: true, value: 400 })
    assigns.length = 0
    loadFaceCover(display, HERO, MEDIUM, onFail)
    expect(assigns).toEqual([{ element: display, src: HERO }])
  })

  it('requests no stand-in after dispose', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    load.dispose()
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS * 2)
    await settleHero('load')
    expect(assigns.map((entry) => entry.src)).toEqual([HERO])
  })

  it('has no stand-in when the cover has no separate medium size', async () => {
    loadFaceCover(display, HERO, HERO, onFail)
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS * 2)
    expect(display.getAttribute('src')).toBeNull()
    await settleHero('error')
    expect(onFail).toHaveBeenCalledTimes(1)
  })
})
