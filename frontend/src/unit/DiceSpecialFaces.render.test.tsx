import { createTextureAtlas } from '../components/diceAtlas'
import type { Vec2 } from '../components/diceArtProjection'
import { fireEvent, render } from '../test/renderWithQueryClient'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import Dice3D from '../components/Dice3D'
import { DiceFallbackSurface } from '../components/DiceFallbackSurface'
import { coverUrlForDisplay } from '../utils/coverImageSource'
import { createComicTextureAtlas } from '../components/diceComicAtlas'
import { getWinningDiceFaceArt } from '../components/diceFaceArt'
import { DEFAULT_DICE_RENDER_CONFIG, getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import { DICE_SPECIAL_FACE_KINDS, getDiceSpecialFaceSymbol, type DiceSymbolBox } from '../components/diceSpecialFaces'
import type { DiceFaceArt, DiceRenderConfig, DiceRenderGlobalConfig, DiceSide } from '../components/diceTypes'
import { cast } from '../utils/cast'

interface PathRecord {
  points: Array<[number, number]>
  color: string
}

interface PaintRecord {
  color: string
  x: number
  y: number
  width: number
  height: number
}

interface ThemeCase {
  name: string
  renderConfig: { global?: Partial<DiceRenderGlobalConfig> } | null
}

function toFullRenderConfig(
  renderConfig: ThemeCase['renderConfig'],
): Partial<DiceRenderConfig> | null {
  if (!renderConfig) return null
  return { global: { ...DEFAULT_DICE_RENDER_CONFIG.global, ...renderConfig.global } }
}

const THEME_CASES: ThemeCase[] = [
  { name: 'night-shift dark', renderConfig: null },
  {
    name: 'night-shift light',
    renderConfig: {
      global: { textColor: '#1a5c52', borderColor: '#b3bcae', backgroundColor: '#eceee8' },
    },
  },
  {
    name: 'newsprint dark',
    renderConfig: {
      global: { textColor: '#e8c987', borderColor: '#4a443b', backgroundColor: '#1c1a17' },
    },
  },
]

let paths: PathRecord[] = []
let currentPath: PathRecord | null = null
let fills: PaintRecord[] = []
let borders: PaintRecord[] = []
let texts: string[] = []

function installCanvasRecorder(): void {
  const ctx = {
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 0,
    font: '',
    textAlign: 'left',
    textBaseline: 'top',
    lineCap: 'butt',
    lineJoin: 'miter',
    fillRect(x: number, y: number, width: number, height: number) {
      fills.push({ color: ctx.fillStyle, x, y, width, height })
    },
    strokeRect(x: number, y: number, width: number, height: number) {
      borders.push({ color: ctx.strokeStyle, x, y, width, height })
    },
    fillText(text: string) {
      texts.push(text)
    },
    drawImage: vi.fn(),
    beginPath() {
      currentPath = { points: [], color: ctx.strokeStyle }
      paths.push(currentPath)
    },
    moveTo(x: number, y: number) {
      currentPath?.points.push([x, y])
    },
    lineTo(x: number, y: number) {
      currentPath?.points.push([x, y])
    },
    closePath() {},
    stroke() {
      if (currentPath) currentPath.color = ctx.strokeStyle
    },
  }
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(
    cast<CanvasRenderingContext2D>(ctx),
  )
}

function resetRecording(): void {
  paths = []
  currentPath = null
  fills = []
  borders = []
  texts = []
}

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

function tileOrigin(face: number, sides: DiceSide): DiceSymbolBox {
  const config = getDiceRenderConfigForSides(sides)
  const cols = Math.ceil(Math.sqrt(sides))
  return {
    x: ((face - 1) % cols) * config.tileSize,
    y: Math.floor((face - 1) / cols) * config.tileSize,
    size: config.tileSize,
  }
}

function expectPathsInsideTile(face: number, sides: DiceSide): void {
  const tile = tileOrigin(face, sides)
  expect(paths.length).toBeGreaterThan(0)
  for (const path of paths) {
    expect(path.points.length).toBeGreaterThan(0)
    for (const [x, y] of path.points) {
      expect(x).toBeGreaterThanOrEqual(tile.x)
      expect(x).toBeLessThanOrEqual(tile.x + tile.size)
      expect(y).toBeGreaterThanOrEqual(tile.y)
      expect(y).toBeLessThanOrEqual(tile.y + tile.size)
    }
  }
}

const SOLIDS: DiceSide[] = [2, 4, 6, 8, 10, 12, 20, 30, 50, 100]

describe('typed special faces on the real dice atlas', () => {
  beforeEach(() => {
    resetRecording()
    installCanvasRecorder()
  })

  it.each(SOLIDS)('paints every action mark inside its exact d%i tile', (sides) => {
    const face = Math.min(3, sides)
    for (const kind of ['roll-again', 'deep-cut', 'finish-him'] as const) {
      const art: DiceFaceArt[] = [
        { face, issueId: null, threadId: null, coverUrl: null, action: { kind } },
      ]
      createComicTextureAtlas(sides, getDiceRenderConfigForSides(sides), art)

      expectPathsInsideTile(face, sides)
      expect(paths.every((path) => path.color === getDiceRenderConfigForSides(sides).textColor)).toBe(true)
      resetRecording()
    }
  })

  it.each([
    ['a missing cover', null],
    ['a special action', { kind: 'roll-again' as const }],
  ])('keeps the coin rim dark when face one has %s', (_label, action) => {
    const config = getDiceRenderConfigForSides(2)
    createComicTextureAtlas(2, config, [{ face: 1, issueId: 1, coverUrl: null, action }])

    // The rim samples this corner, so it must be the last colour painted there.
    const margin = config.tileSize * Math.max(config.uvInset, 0.01)
    const inCorner = fills.filter((paint) => paint.x === 0 && paint.y === 0)
    expect(inCorner.at(-1)).toEqual({ color: config.edgeColor, x: 0, y: 0, width: margin, height: margin })
    expect(config.edgeColor).not.toBe(config.backgroundColor)
  })

  it('keeps action, cover, missing-cover and unused faces separate on one die', () => {
    const sides: DiceSide = 6
    const art: DiceFaceArt[] = [
      { face: 1, issueId: 0, threadId: 1, coverUrl: 'https://covers.test/zero.jpg', identityLabel: 'Issue zero' },
      { face: 2, issueId: 101, threadId: 2, coverUrl: null, identityLabel: 'Issue 101' },
      { face: 3, issueId: null, threadId: null, coverUrl: null, action: { kind: 'roll-again' } },
    ]
    createComicTextureAtlas(sides, getDiceRenderConfigForSides(sides), art)

    expectPathsInsideTile(3, sides)
    expect(texts).toContain('2')
    expect(texts).toContain('—')
    const actionTile = tileOrigin(3, sides)
    const insideActionTile = (paint: PaintRecord) =>
      paint.x >= actionTile.x && paint.x < actionTile.x + actionTile.size
      && paint.y >= actionTile.y && paint.y < actionTile.y + actionTile.size
    expect(borders.some(insideActionTile)).toBe(true)
    expect(fills).toContainEqual(expect.objectContaining({ x: actionTile.x, y: actionTile.y }))
    // The covered face paints only its seam tile (the cover itself is a DOM
    // image over the WebGL canvas, never atlas pixels); no action stroke
    // lands inside it.
    const coverTile = tileOrigin(1, sides)
    expect(paths.every((path) => path.points.every(([x, y]) =>
      x < coverTile.x || x >= coverTile.x + coverTile.size
      || y < coverTile.y || y >= coverTile.y + coverTile.size,
    ))).toBe(true)
    expect(fills.some((paint) =>
      paint.x === coverTile.x && paint.y === coverTile.y && paint.width === coverTile.size,
    )).toBe(true)
  })

  it.each(THEME_CASES)('uses the configured theme ink and tile colors in $name', ({ renderConfig }) => {
    const sides: DiceSide = 6
    const art: DiceFaceArt[] = [
      { face: 2, issueId: null, coverUrl: null, action: { kind: 'finish-him' } },
    ]
    const config = getDiceRenderConfigForSides(sides, toFullRenderConfig(renderConfig))
    createComicTextureAtlas(sides, config, art)
    const tile = tileOrigin(2, sides)

    expect(paths.every((path) => path.color === config.textColor)).toBe(true)
    expect(fills).toContainEqual(expect.objectContaining({
      color: config.backgroundColor, x: tile.x, y: tile.y,
    }))
    expect(borders.some((border) =>
      border.color === config.borderColor
      && border.x >= tile.x && border.x < tile.x + tile.size
      && border.y >= tile.y && border.y < tile.y + tile.size)).toBe(true)
  })
})

describe('special faces when WebGL is unavailable', () => {
  // No canvas recorder and no module mock: in jsdom the real three.js
  // WebGLRenderer cannot create a WebGL context, so Dice3D takes its typed
  // action fallback exactly as it does on a device without WebGL.
  it('uses the typed action fallback when WebGL is unavailable', () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => undefined)
    const art: DiceFaceArt[] = [
      { face: 1, issueId: null, coverUrl: null, action: { kind: 'deep-cut' } },
    ]
    const { getByTestId } = render(<Dice3D sides={6} value={1} faceArt={art} />)

    expect(getByTestId('dice-3d-fallback')).toHaveAttribute('data-face-state', 'action')
    expect(getByTestId('dice-3d-fallback')).toHaveAttribute('data-action-kind', 'deep-cut')
    expect(getByTestId('dice-special-face-icon')).toHaveAttribute('data-special-face', 'deep-cut')
    expect(errorSpy).toHaveBeenCalled()
  })
})

describe('special faces on the exact-identity fallback surface', () => {
  it.each(['roll-again', 'deep-cut', 'finish-him'] as const)(
    'renders an accessible %s identity instead of a missing comic cover',
    (kind) => {
      const action = kind === 'roll-again'
        ? { kind }
        : { kind, target: { issueId: 0, identityLabel: 'Issue zero', reason: 'oldest' } }
      const art: DiceFaceArt[] = [{ face: 1, issueId: null, coverUrl: null, action }]
      const winning = getWinningDiceFaceArt(art, 6, 1)
      const { getByTestId, getByRole, queryByText } = render(
        <DiceFallbackSurface faceArt={art} winningFace={winning} />,
      )

      expect(getByTestId('dice-3d-fallback')).toHaveAttribute('data-face-state', 'action')
      expect(getByTestId('dice-3d-fallback')).toHaveAttribute('data-action-kind', kind)
      expect(getByTestId('dice-special-face-icon')).toHaveAttribute('data-special-face', kind)
      expect(getByRole('img').getAttribute('aria-label')).toContain(
        kind === 'roll-again' ? 'Roll Again' : kind === 'deep-cut' ? 'Deep Cut' : 'Finish Him!',
      )
      expect(queryByText('Die face 1')).not.toBeInTheDocument()
    },
  )

  it('keeps the exact fallback issue when the provider only has the medium cover', () => {
    const coverUrl = 'https://comicvine.gamespot.com/a/uploads/scale_medium/7/72524/5331596-5980831526-RCO00.jpg'
    const art: DiceFaceArt[] = [{ face: 1, issueId: 42, threadId: 1, coverUrl }]
    const winning = getWinningDiceFaceArt(art, 6, 1)
    const { container, getByTestId } = render(<DiceFallbackSurface faceArt={art} winningFace={winning} />)
    const hero = container.querySelector('.dice-3d-fallback-art img')
    if (!hero) throw new Error('Missing hero cover')
    fireEvent.error(hero)
    expect(getByTestId('dice-3d-fallback')).toHaveAttribute('data-issue-id', '42')
    expect(container.querySelector('.dice-3d-fallback-art img')).toHaveAttribute('src', coverUrl)
  })

  it('paints the winning cover at hero resolution with primary fetch priority (#7087)', () => {
    const coverUrl = 'https://comicvine.gamespot.com/a/uploads/scale_small/11/117763/2403520-cover.jpg'
    const art: DiceFaceArt[] = [{ face: 1, issueId: 42, threadId: 1, coverUrl }]
    const winning = getWinningDiceFaceArt(art, 6, 1)
    const { container } = render(<DiceFallbackSurface faceArt={art} winningFace={winning} />)

    const image = container.querySelector<HTMLImageElement>('.dice-3d-fallback-art img')
    if (!image) throw new Error('Missing fallback cover art')
    expect(image.getAttribute('src')).toBe(coverUrlForDisplay(coverUrl, 'hero'))
    expect(image.getAttribute('src')).toContain('/scale_large/')
    // React sets the fetchpriority attribute; repeat the same assertion in
    // Dice3D.art.test.tsx against the IDL the art layer assigns directly.
    expect(image.getAttribute('fetchpriority')).toBe('high')
  })
})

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
  it.each(SOLIDS)('keeps every painted stroke and numeral inside its d%i face', (sides) => {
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
