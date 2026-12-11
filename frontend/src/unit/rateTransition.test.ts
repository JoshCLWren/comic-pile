import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { DiceFaceArt } from '../components/diceTypes'
import {
  coverUrlForSettledFace,
  faceForSettledIdentity,
  readDieRect,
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

  it('falls back to the canvas when the face is hidden, absent, or unknown', () => {
    faceImage.style.visibility = 'hidden'
    expect(readDieRect(3)).toEqual({ left: 20, top: 40, width: 320, height: 320 })

    faceImage.style.visibility = 'visible'
    expect(readDieRect(4)).toEqual({ left: 20, top: 40, width: 320, height: 320 })
    expect(readDieRect(null)).toEqual({ left: 20, top: 40, width: 320, height: 320 })
  })

  it('reads the shared Rate artwork rectangle', () => {
    expect(readRateRect()).toEqual({ left: 0, top: 0, width: 900, height: 700 })
  })
})

describe('Rate transition identity', () => {
  const art: DiceFaceArt[] = [
    { face: 1, issueId: 10, threadId: 1, coverUrl: null },
    { face: 2, issueId: 20, threadId: 2, coverUrl: 'https://cdn.test/cover-20.jpg' },
  ]

  it('resolves the cover for the exact settled face only', () => {
    expect(coverUrlForSettledFace(art, 2)).toBe('https://cdn.test/cover-20.jpg')
    expect(coverUrlForSettledFace(art, 1)).toBeNull()
    expect(coverUrlForSettledFace(art, 9)).toBeNull()
  })

  it('prefers the remapped thread, then the issue, and keeps issue 0 real', () => {
    const pool = [
      { id: 7, issue_id: 0 },
      { id: 8, issue_id: 20 },
    ]
    expect(faceForSettledIdentity(pool, { face: 2, issueId: 999, threadId: 8 })).toBe(2)
    expect(faceForSettledIdentity(pool, { face: 1, issueId: 0, threadId: 99 })).toBe(1)
    expect(faceForSettledIdentity(pool, { face: 1, issueId: 404, threadId: null })).toBeNull()
  })
})
