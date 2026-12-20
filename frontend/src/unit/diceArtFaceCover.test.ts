import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { HERO_STAND_IN_DELAY_MS, loadFaceCover } from '../components/diceArtFaceCover'
import { resetCoverImageCacheForTests } from '../utils/coverImageSource'

const HERO = 'https://comicvine.gamespot.com/a/uploads/scale_large/9/99/face.jpg'
const MEDIUM = 'https://comicvine.gamespot.com/a/uploads/scale_medium/9/99/face.jpg'

/** Every `src` assignment, with the element it went to. */
const assigns: Array<{ element: HTMLImageElement; src: string }> = []
const originalSrc = Object.getOwnPropertyDescriptor(HTMLImageElement.prototype, 'src')!

function heroProbe(display: HTMLImageElement): HTMLImageElement {
  const probe = assigns.find((entry) => entry.element !== display && entry.src === HERO)?.element
  if (probe == null) throw new Error('No detached hero request')
  return probe
}

describe('loadFaceCover', () => {
  let display: HTMLImageElement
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

  it('paints a fast hero alone with no medium request', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    display.dispatchEvent(new Event('load'))
    await load.settled
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS * 2)
    expect(display.src).toBe(HERO)
    expect(display.dataset.state).toBe('loaded')
    expect(display.dataset.heroState).toBe('loaded')
    expect(assigns.map((entry) => entry.src)).toEqual([HERO])
  })

  it('paints the medium stand-in while the hero is pending, then switches to the hero in place', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    expect(display.src).toBe(HERO)
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS)
    expect(display.src).toBe(MEDIUM)
    const probe = heroProbe(display)

    display.dispatchEvent(new Event('load'))
    await load.settled
    expect(display.dataset.state).toBe('loaded')
    expect(display.dataset.heroState).toBe('pending')

    probe.dispatchEvent(new Event('load'))
    expect(display.src).toBe(HERO)
    display.dispatchEvent(new Event('load'))
    expect(display.dataset.state).toBe('loaded')
    expect(display.dataset.heroState).toBe('loaded')
    expect(onFail).not.toHaveBeenCalled()
  })

  it('keeps the medium fallback when the hero fails before the grace period', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    display.dispatchEvent(new Event('error'))
    expect(display.src).toBe(MEDIUM)
    expect(display.dataset.heroState).toBe('failed')
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS * 2)
    expect(assigns.map((entry) => entry.src)).toEqual([HERO, MEDIUM])

    display.dispatchEvent(new Event('load'))
    await load.settled
    expect(display.dataset.state).toBe('loaded')
    expect(display.src).toBe(MEDIUM)
  })

  it('keeps the stand-in when the pending hero then fails', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS)
    display.dispatchEvent(new Event('load'))
    await load.settled
    heroProbe(display).dispatchEvent(new Event('error'))
    expect(display.src).toBe(MEDIUM)
    expect(display.dataset.state).toBe('loaded')
    expect(display.dataset.heroState).toBe('failed')
    expect(onFail).not.toHaveBeenCalled()
  })

  it('waits for a pending hero when the stand-in fails, and removes the face only when both fail', async () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS)
    display.dispatchEvent(new Event('error'))
    expect(onFail).not.toHaveBeenCalled()
    expect(display.dataset.state).toBe('loading')

    heroProbe(display).dispatchEvent(new Event('error'))
    await load.settled
    expect(onFail).toHaveBeenCalledTimes(1)
    expect(display.dataset.state).toBe('error')
  })

  it('requests no stand-in after dispose', () => {
    const load = loadFaceCover(display, HERO, MEDIUM, onFail)
    load.dispose()
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS * 2)
    expect(assigns.map((entry) => entry.src)).toEqual([HERO])
  })

  it('has no stand-in when the cover has no separate medium size', () => {
    loadFaceCover(display, HERO, HERO, onFail)
    vi.advanceTimersByTime(HERO_STAND_IN_DELAY_MS * 2)
    expect(assigns.map((entry) => entry.src)).toEqual([HERO])
    display.dispatchEvent(new Event('error'))
    expect(onFail).toHaveBeenCalledTimes(1)
  })
})
