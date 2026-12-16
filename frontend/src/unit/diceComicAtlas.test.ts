import { afterEach, describe, expect, it, vi } from 'vitest'
import { createComicTextureAtlas } from '../components/diceComicAtlas'
import { createTextureAtlas } from '../components/diceAtlas'
import { getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { DICE_SPECIAL_FACE_KINDS, getDiceSpecialFaceSymbol } from '../components/diceSpecialFaces'
import type { DiceFaceArt, DiceSide } from '../components/diceTypes'
import type { Vec2 } from '../components/diceArtProjection'
import { cast } from '../utils/cast'

afterEach(() => { vi.restoreAllMocks() })

const solids: DiceSide[] = [2, 4, 6, 8, 10, 12, 20, 30, 50, 100]

interface Mark {
  x: number
  y: number
  radius: number
}

function recordPaint() {
  const marks: Mark[] = []
  const glyphs: Mark[] = []
  const ctx = {
    lineWidth: 0,
    font: '',
    fillRect() {}, strokeRect() {}, beginPath() {}, stroke() {}, closePath() {},
    moveTo(x: number, y: number) { marks.push({ x, y, radius: ctx.lineWidth / 2 }) },
    lineTo(x: number, y: number) { ctx.moveTo(x, y) },
    fillText(text: string, x: number, y: number) {
      const size = Number.parseFloat(ctx.font.split('px')[0].split(' ').pop() ?? '')
      for (const sx of [-1, 1]) {
        for (const sy of [-1, 1]) {
          glyphs.push({ x: x + sx * size * text.length * 0.33, y: y + sy * size * 0.45, radius: 0 })
        }
      }
    },
  }
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(cast<CanvasRenderingContext2D>(ctx))
  return { marks, glyphs }
}

// Minimum signed distance to the actual face edges, independent of the fitter.
function clearance(outline: Vec2[], mark: Mark, width: number, height: number) {
  const u = mark.x
  const v = height - mark.y
  return Math.min(...outline.map(([a, b], i) => {
    const [c, d] = outline[(i + 1) % outline.length]
    const dx = (c - a) * width
    const dy = (d - b) * height
    return (dx * (v - b * height) - dy * (u - a * width)) / Math.hypot(dx, dy) - mark.radius
  }))
}

describe('mesh-driven face artwork', () => {
  it.each(solids)('keeps every painted stroke and numeral inside its d%i face', (sides) => {
    const { marks, glyphs } = recordPaint()
    const config = getDiceRenderConfigForSides(sides)
    const numbers = createTextureAtlas(sides, config)
    const width = numbers.cols * config.tileSize
    const height = numbers.rows * config.tileSize
    expect(numbers.frames.size).toBe(sides)
    expect(glyphs).toHaveLength(4 * sides)
    for (const [face, frame] of numbers.frames) {
      expect(frame.outline.length).toBeGreaterThanOrEqual(3)
      expect(frame.uvOutline.length).toBeGreaterThanOrEqual(3)
      for (const point of glyphs.slice((face - 1) * 4, face * 4)) {
        expect(clearance(frame.uvOutline, point, width, height)).toBeGreaterThan(0)
      }
    }
    numbers.geometry.dispose()
    numbers.texture.dispose()

    for (const kind of DICE_SPECIAL_FACE_KINDS) {
      marks.length = 0
      const art: DiceFaceArt[] = Array.from({ length: sides }, (_, i) => ({
        face: i + 1, issueId: null, coverUrl: null, action: { kind },
      }))
      const atlas = createComicTextureAtlas(sides, config, art)
      const count = getDiceSpecialFaceSymbol(kind).flatMap(path => path.points).length
      expect(marks).toHaveLength(count * sides)
      for (const [face, frame] of atlas.frames) {
        const painted = marks.slice((face - 1) * count, face * count)
        const gaps = painted.map(point => clearance(frame.uvOutline, point, width, height))
        expect(Math.min(...gaps), kind + ' on face ' + face).toBeGreaterThan(0.5)
        expect(painted[0].radius).toBeGreaterThan(1)
        if (sides === 20) {
          // Compare directly to the three UV vertices sent to WebGL.
          const uv = atlas.geometry.getAttribute('uv')
          const triangle = [0, 1, 2].map((i): Vec2 => {
            const index = (face - 1) * 3 + i
            return [uv.getX(index), uv.getY(index)]
          })
          expect(frame.uvOutline).toHaveLength(3)
          for (const vertex of triangle) expect(frame.uvOutline).toContainEqual(vertex)
          expect(Math.max(...painted.map(p => p.y)) - Math.min(...painted.map(p => p.y)))
            .toBeGreaterThan(config.tileSize * 0.2)
        }
      }
      atlas.geometry.dispose()
      atlas.texture.dispose()
    }
  })
})
