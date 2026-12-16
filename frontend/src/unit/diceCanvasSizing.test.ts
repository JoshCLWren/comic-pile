import { describe, expect, it } from 'vitest'
import {
  applyDiceCanvasSize,
  resolveDiceCanvasSize,
  type DiceCanvasRenderer,
} from '../components/diceCanvasSizing'

/** The fractional devicePixelRatio from the Firefox report (#7129). */
const REPORTED_DPR = 1.0909090909090908

describe('resolveDiceCanvasSize (#7129)', () => {
  it('floors the backing store like Three.js at the reported fractional DPR', () => {
    const size = resolveDiceCanvasSize(350, 480, REPORTED_DPR)
    expect(size).toMatchObject({
      cssWidth: 350,
      cssHeight: 480,
      pixelRatio: REPORTED_DPR,
      bufferWidth: 381,
      bufferHeight: 523,
    })
  })

  it('pins the bug condition: Three rounds the viewport past the floored buffer', () => {
    // Three's setViewport rounds css * pixelRatio, setSize floors it; at this
    // geometry the rounded viewport (382x524) exceeds the buffer (381x523),
    // which is exactly Firefox's "destination rect smaller than the viewport".
    expect(Math.round(350 * REPORTED_DPR)).toBe(382)
    expect(Math.round(480 * REPORTED_DPR)).toBe(524)
    const size = resolveDiceCanvasSize(350, 480, REPORTED_DPR)
    // The logical viewport we hand Three must round back onto the buffer.
    expect(Math.round(size.viewportWidth * size.pixelRatio)).toBe(size.bufferWidth)
    expect(Math.round(size.viewportHeight * size.pixelRatio)).toBe(size.bufferHeight)
  })

  it('keeps viewport == buffer for integer, high and fractional DPRs', () => {
    const cases: Array<[number, number, number]> = [
      [200, 200, 1],
      [200, 150, 2],
      [480, 350, REPORTED_DPR],
      [333, 257, 1.5],
      [390, 844, 2.75],
      [120, 90, 0.5],
      [1, 1, REPORTED_DPR],
      [1760, 529, REPORTED_DPR],
    ]
    for (const [cssW, cssH, dpr] of cases) {
      const size = resolveDiceCanvasSize(cssW, cssH, dpr)
      expect(size.bufferWidth).toBe(Math.max(1, Math.floor(cssW * size.pixelRatio)))
      expect(size.bufferHeight).toBe(Math.max(1, Math.floor(cssH * size.pixelRatio)))
      expect(Math.round(size.viewportWidth * size.pixelRatio)).toBe(size.bufferWidth)
      expect(Math.round(size.viewportHeight * size.pixelRatio)).toBe(size.bufferHeight)
    }
  })

  it('clamps the pixel ratio to 2 and falls back to 1 for invalid DPRs', () => {
    expect(resolveDiceCanvasSize(100, 100, 3).pixelRatio).toBe(2)
    expect(resolveDiceCanvasSize(100, 100, 3).bufferWidth).toBe(200)
    for (const dpr of [0, -1, Number.NaN, Number.POSITIVE_INFINITY]) {
      const size = resolveDiceCanvasSize(120, 80, dpr)
      expect(size.pixelRatio).toBe(1)
      expect(size.bufferWidth).toBe(120)
      expect(size.bufferHeight).toBe(80)
    }
  })

  it('floors fractional CSS sizes and never resolves below a 1px buffer', () => {
    const size = resolveDiceCanvasSize(350.9, 479.2, REPORTED_DPR)
    expect(size.cssWidth).toBe(350)
    expect(size.cssHeight).toBe(479)
    expect(size.bufferWidth).toBe(381)
    expect(resolveDiceCanvasSize(0, 0, REPORTED_DPR).bufferWidth).toBe(1)
  })
})

describe('applyDiceCanvasSize (#7129)', () => {
  it('applies pixel ratio, CSS size, then the buffer-pinned viewport and scissor', () => {
    const calls: Array<[string, ...number[]]> = []
    const renderer: DiceCanvasRenderer = {
      setPixelRatio: (ratio) => calls.push(['setPixelRatio', ratio]),
      setSize: (w, h) => calls.push(['setSize', w, h]),
      setViewport: (x, y, w, h) => calls.push(['setViewport', x, y, w, h]),
      setScissor: (x, y, w, h) => calls.push(['setScissor', x, y, w, h]),
    }

    const size = resolveDiceCanvasSize(350, 480, REPORTED_DPR)
    applyDiceCanvasSize(renderer, size)

    expect(calls).toEqual([
      ['setPixelRatio', REPORTED_DPR],
      ['setSize', 350, 480],
      ['setViewport', 0, 0, 381 / REPORTED_DPR, 523 / REPORTED_DPR],
      ['setScissor', 0, 0, 381 / REPORTED_DPR, 523 / REPORTED_DPR],
    ])
  })
})
