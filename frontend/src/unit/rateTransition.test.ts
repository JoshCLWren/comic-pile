import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { DiceFaceArt } from '../components/diceTypes'
import {
  coverUrlForSettledFace,
  faceForSettledIdentity,
  readDieFaceCoverSrc,
  readDieRect,
  readDieVisibleRect,
  readRateRect,
} from '../pages/RollPage/rateTransition'

function asRect(left: number, top: number, width: number, height: number): DOMRect {
  // SAFETY: this literal supplies every DOMRect field the transition reads.
  return {
    left, top, width, height,
    right: left + width, bottom: top + height, x: left, y: top,
    toJSON: () => ({}),
  } as DOMRect
}

describe('Rate transition geometry (#6638)', () => {
  let faceImage: HTMLImageElement
  let canvas: HTMLCanvasElement
  let rateArt: HTMLDivElement

  beforeEach(() => {
    const dieHost = document.createElement('div')
    dieHost.id = 'main-die-3d'
    canvas = document.createElement('canvas')
    dieHost.appendChild(canvas)

    const artLayer = document.createElement('div')
    artLayer.className = 'dice-art-layer'
    faceImage = document.createElement('img')
    faceImage.dataset.dieFace = '3'
    artLayer.appendChild(faceImage)

    rateArt = document.createElement('div')
    rateArt.className = 'roll-rate-art'
    dieHost.appendChild(artLayer)
    document.body.append(dieHost, rateArt)

    vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
      if (this === faceImage) return asRect(120, 140, 90, 120)
      if (this === canvas) return asRect(20, 40, 320, 320)
      if (this === rateArt) return asRect(0, 0, 900, 700)
      return asRect(0, 0, 0, 0)
    })
  })

  afterEach(() => {
    vi.restoreAllMocks()
    document.body.innerHTML = ''
  })

  it('transports from the visible projected winning face, not the canvas', () => {
    expect(readDieRect(3)).toEqual({ left: 120, top: 140, width: 90, height: 120 })
  })

  it('returns no geometry when the projected face is hidden, absent, or unknown', () => {
    faceImage.style.visibility = 'hidden'
    expect(readDieRect(3)).toBeNull()

    faceImage.style.visibility = 'visible'
    expect(readDieRect(4)).toBeNull()
    expect(readDieRect(null)).toBeNull()
  })

  it('reads the painted face cover only once the image actually loaded', () => {
    faceImage.src = 'https://covers.test/winner-small.jpg'
    expect(readDieFaceCoverSrc(3)).toBeNull()

    Object.defineProperty(faceImage, 'complete', { configurable: true, value: true })
    Object.defineProperty(faceImage, 'naturalWidth', { configurable: true, value: 120 })
    expect(readDieFaceCoverSrc(3)).toBe('https://covers.test/winner-small.jpg')
    expect(readDieFaceCoverSrc(4)).toBeNull()
  })

  it('reads the shared Rate artwork rectangle', () => {
    expect(readRateRect()).toEqual({ left: 0, top: 0, width: 900, height: 700 })
  })

  it('applies the visibility gate to the canvas fallback (#7388)', () => {
    // No projected face image: the die canvas is the only geometry left.
    faceImage.remove()
    expect(readDieVisibleRect(3)).toEqual({ left: 20, top: 40, width: 320, height: 320 })

    // A hidden canvas still has a layout box, but it is not a readable die.
    canvas.style.visibility = 'hidden'
    expect(readDieVisibleRect(3)).toBeNull()

    canvas.style.visibility = 'visible'
    canvas.style.display = 'none'
    expect(readDieVisibleRect(3)).toBeNull()
  })
})

describe('Rate transition identity', () => {
  const art: DiceFaceArt[] = [
    { face: 1, issueId: 10, threadId: 1, coverUrl: null },
    { face: 2, issueId: 20, threadId: 2, coverUrl: 'https://cdn.test/cover-20.jpg' },
    {
      face: 3,
      issueId: 30,
      threadId: 3,
      coverUrl: 'https://comicvine.gamespot.com/a/uploads/scale_small/9/99999/30-cover.jpg',
    },
  ]

  it('resolves the cover for the exact settled face only', () => {
    expect(coverUrlForSettledFace(art, 2)).toBe('https://cdn.test/cover-20.jpg')
    expect(coverUrlForSettledFace(art, 1)).toBeNull()
    expect(coverUrlForSettledFace(art, 9)).toBeNull()
  })

  it('warm-resolves the same hero variant painted on the die, never a downgrade (#7087)', () => {
    const hero = coverUrlForSettledFace(art, 3)
    expect(hero).toBe('https://comicvine.gamespot.com/a/uploads/scale_large/9/99999/30-cover.jpg')
    expect(hero).not.toContain('/scale_medium/')
    expect(hero).not.toContain('/scale_small/')
    expect(hero).not.toContain('/original/')
  })

  it('matches only the exact issue that was rated and keeps issue 0 real', () => {
    const pool = [
      { id: 7, issue_id: 0 },
      { id: 8, issue_id: 20 },
    ]
    expect(faceForSettledIdentity(pool, { face: 2, issueId: 20, threadId: 8 })).toBe(2)
    expect(faceForSettledIdentity(pool, { face: 1, issueId: 0, threadId: 99 })).toBe(1)
    expect(faceForSettledIdentity(pool, { face: 1, issueId: 404, threadId: null })).toBeNull()
  })

  it('refuses a surviving thread that advanced to a different issue', () => {
    // Same thread id 8 as the rated face, but the refreshed issue is 999.
    expect(faceForSettledIdentity(
      [{ id: 8, issue_id: 999 }],
      { face: 2, issueId: 20, threadId: 8 },
    )).toBeNull()
    // Without a provable issue identity there is nothing exact to animate to.
    expect(faceForSettledIdentity(
      [{ id: 8, issue_id: 20 }],
      { face: 2, issueId: null, threadId: 8 },
    )).toBeNull()
  })
})
