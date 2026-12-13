import { describe, expect, it } from 'vitest'
import {
  DICE_SPECIAL_FACE_KINDS,
  diceSpecialFaceAriaLabel,
  diceSpecialFaceLabel,
  diceSpecialFaceTargetLabel,
  drawDiceSpecialFaceSymbol,
  getDiceSpecialFaceSymbol,
  normalizeDiceSpecialFace,
  type DiceSymbolPath,
} from '../components/diceSpecialFaces'
import { cast } from '../utils/cast'

interface RecordedPath {
  points: Array<[number, number]>
  closed: boolean
}

function recordingContext() {
  const paths: RecordedPath[] = []
  const strokes: string[] = []
  let current: RecordedPath | null = null
  const ctx = {
    strokeStyle: '',
    lineWidth: 0,
    lineCap: 'butt',
    lineJoin: 'miter',
    beginPath: () => {
      current = { points: [], closed: false }
      paths.push(current)
    },
    moveTo: (x: number, y: number) => current?.points.push([x, y]),
    lineTo: (x: number, y: number) => current?.points.push([x, y]),
    closePath: () => {
      if (current) current.closed = true
    },
    stroke: () => {
      strokes.push(ctx.strokeStyle)
    },
  }
  return { ctx: cast<CanvasRenderingContext2D>(ctx), paths, strokes }
}

function points(paths: readonly DiceSymbolPath[]): Array<[number, number]> {
  return paths.flatMap((path) => path.points.map(([x, y]) => [x, y] as [number, number]))
}

describe('typed special Roll faces', () => {
  it('names all three descriptor types consistently', () => {
    expect(DICE_SPECIAL_FACE_KINDS.map((kind) => diceSpecialFaceLabel(kind))).toEqual([
      'Roll Again',
      'Deep Cut',
      'Finish Him!',
    ])
    expect(diceSpecialFaceLabel({ kind: 'roll-again' })).toBe('Roll Again')
    expect(diceSpecialFaceLabel({ kind: 'deep-cut' })).toBe('Deep Cut')
    expect(diceSpecialFaceLabel({ kind: 'finish-him' })).toBe('Finish Him!')
  })

  it('gives ranked actions a target in their accessible name', () => {
    const deep = {
      kind: 'deep-cut' as const,
      target: { issueId: 42, identityLabel: 'Saga #7', reason: 'oldest last read' },
    }
    expect(diceSpecialFaceTargetLabel(deep)).toBe('Saga #7')
    expect(diceSpecialFaceAriaLabel(deep)).toBe('Deep Cut: Saga #7, oldest last read')
    expect(diceSpecialFaceTargetLabel({ kind: 'roll-again' })).toBeNull()
    expect(diceSpecialFaceAriaLabel({ kind: 'roll-again' })).toBe('Roll Again: roll this die again')
    expect(diceSpecialFaceAriaLabel({ kind: 'finish-him' })).toBe(
      'Finish Him!: resolve to a comic already on this die',
    )
  })

  it('normalizes only well-formed descriptors and drops an invalid target', () => {
    expect(normalizeDiceSpecialFace({ kind: 'roll-again' })).toEqual({ kind: 'roll-again' })
    expect(normalizeDiceSpecialFace({
      kind: 'deep-cut',
      target: { issueId: 0, threadId: 8, identityLabel: 'Issue zero', reason: 'oldest' },
    })).toEqual({
      kind: 'deep-cut',
      target: { issueId: 0, threadId: 8, identityLabel: 'Issue zero', reason: 'oldest' },
    })
    expect(normalizeDiceSpecialFace({ kind: 'finish-him', target: { issueId: -1 } })).toEqual({
      kind: 'finish-him',
    })
    expect(normalizeDiceSpecialFace({ kind: 'finish-him', target: { issueId: 1.5 } })).toEqual({
      kind: 'finish-him',
    })
    expect(normalizeDiceSpecialFace({ kind: 'nope' })).toBeNull()
    expect(normalizeDiceSpecialFace(null)).toBeNull()
    expect(normalizeDiceSpecialFace('roll-again')).toBeNull()
  })

  it('defines distinct minimalist marks inside the normalized tile', () => {
    const signatures = new Set<string>()
    for (const kind of DICE_SPECIAL_FACE_KINDS) {
      const symbol = getDiceSpecialFaceSymbol(kind)
      expect(symbol.length).toBeGreaterThan(0)
      for (const [x, y] of points(symbol)) {
        expect(x).toBeGreaterThanOrEqual(0)
        expect(x).toBeLessThanOrEqual(1)
        expect(y).toBeGreaterThanOrEqual(0)
        expect(y).toBeLessThanOrEqual(1)
      }
      signatures.add(JSON.stringify(symbol))
    }
    expect(signatures.size).toBe(DICE_SPECIAL_FACE_KINDS.length)
  })

  it('paints the mark rigidly inside the requested box and scales its stroke', () => {
    for (const kind of DICE_SPECIAL_FACE_KINDS) {
      const { ctx, paths, strokes } = recordingContext()
      const box = { x: 100, y: 50, size: 200 }
      drawDiceSpecialFaceSymbol(ctx, kind, box, '#0a6b77')

      expect(paths).toHaveLength(getDiceSpecialFaceSymbol(kind).length)
      expect(strokes.every((color) => color === '#0a6b77')).toBe(true)
      expect(ctx.lineWidth).toBeCloseTo(11)
      for (const [x, y] of paths.flatMap((path) => path.points)) {
        expect(x).toBeGreaterThanOrEqual(box.x)
        expect(x).toBeLessThanOrEqual(box.x + box.size)
        expect(y).toBeGreaterThanOrEqual(box.y)
        expect(y).toBeLessThanOrEqual(box.y + box.size)
      }
    }
  })

  it('keeps the configured ink in both light and dark theme values', () => {
    for (const ink of ['#1a5c52', '#e8c987', '#f3ede2']) {
      const { ctx, strokes } = recordingContext()
      drawDiceSpecialFaceSymbol(ctx, 'finish-him', { x: 0, y: 0, size: 64 }, ink)
      expect(strokes.every((color) => color === ink)).toBe(true)
    }
  })
})
