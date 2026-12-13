import { act, render } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import Dice3D from '../components/Dice3D'
import { DiceFallbackSurface } from '../components/DiceFallbackSurface'
import { getWinningDiceFaceArt } from '../components/diceFaceArt'
import { getDiceRenderConfigForSides } from '../components/diceRenderConfig'
import type { DiceFaceArt, DiceRenderConfig, DiceSide } from '../components/diceTypes'
import { cast } from '../utils/cast'

const webglState = vi.hoisted(() => ({ fail: false }))

vi.mock('three', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three')>()
  class FakeWebGLRenderer {
    domElement = document.createElement('canvas')
    constructor() {
      if (webglState.fail) throw new Error('WebGL unavailable')
    }
    setSize() {}
    setPixelRatio() {}
    setClearColor() {}
    render() {}
    dispose() {}
  }
  return { ...actual, WebGLRenderer: FakeWebGLRenderer }
})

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

const frameCallbacks: FrameRequestCallback[] = []
let frameClockMs = 0
let paths: PathRecord[] = []
let currentPath: PathRecord | null = null
let fills: PaintRecord[] = []
let borders: PaintRecord[] = []
let texts: string[] = []

function stepFrames(count = 1): void {
  for (let index = 0; index < count; index += 1) {
    const pending = frameCallbacks.splice(0)
    frameClockMs += 16
    act(() => {
      for (const callback of pending) callback(frameClockMs)
    })
  }
}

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

beforeEach(() => {
  frameCallbacks.length = 0
  frameClockMs = 0
  webglState.fail = false
  resetRecording()
  vi.stubGlobal('requestAnimationFrame', (callback: FrameRequestCallback) => frameCallbacks.push(callback))
  vi.stubGlobal('cancelAnimationFrame', vi.fn())
  installCanvasRecorder()
})

afterEach(() => {
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

function tileOrigin(face: number, sides: DiceSide): { x: number; y: number; size: number } {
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
  it.each(SOLIDS)('paints every action mark inside its exact d%i tile', (sides) => {
    const face = Math.min(3, sides)
    for (const kind of ['roll-again', 'deep-cut', 'finish-him'] as const) {
      const art: DiceFaceArt[] = [
        { face, issueId: null, threadId: null, coverUrl: null, action: { kind } },
      ]
      const { unmount } = render(<Dice3D sides={sides} value={face} lockMotion faceArt={art} />)
      stepFrames(1)

      expectPathsInsideTile(face, sides)
      expect(paths.every((path) => path.color === getDiceRenderConfigForSides(sides).textColor)).toBe(true)
      unmount()
      resetRecording()
    }
  })

  it('keeps action, cover, missing-cover and unused faces separate on one die', () => {
    const sides: DiceSide = 6
    const art: DiceFaceArt[] = [
      { face: 1, issueId: 0, threadId: 1, coverUrl: 'https://covers.test/zero.jpg', identityLabel: 'Issue zero' },
      { face: 2, issueId: 101, threadId: 2, coverUrl: null, identityLabel: 'Issue 101' },
      { face: 3, issueId: null, threadId: null, coverUrl: null, action: { kind: 'roll-again' } },
    ]
    const { container } = render(<Dice3D sides={sides} value={3} lockMotion faceArt={art} />)
    stepFrames(1)

    expectPathsInsideTile(3, sides)
    expect(container.querySelectorAll('.dice-art-layer img')).toHaveLength(1)
    expect(texts).toContain('2')
    expect(texts).toContain('—')
    const actionTile = tileOrigin(3, sides)
    const insideActionTile = (paint: PaintRecord) =>
      paint.x >= actionTile.x && paint.x < actionTile.x + actionTile.size
      && paint.y >= actionTile.y && paint.y < actionTile.y + actionTile.size
    expect(borders.some(insideActionTile)).toBe(true)
    expect(fills).toContainEqual(expect.objectContaining({ x: actionTile.x, y: actionTile.y }))
  })

  it.each([
    ['night-shift dark', null],
    ['night-shift light', {
      global: { textColor: '#1a5c52', borderColor: '#b3bcae', backgroundColor: '#eceee8' },
    }],
    ['newsprint dark', {
      global: { textColor: '#e8c987', borderColor: '#4a443b', backgroundColor: '#1c1a17' },
    }],
  ] as Array<[string, Partial<DiceRenderConfig> | null]>)(
    'uses the configured theme ink and tile colors in %s',
    (_name, renderConfig) => {
      const sides: DiceSide = 6
      const art: DiceFaceArt[] = [
        { face: 2, issueId: null, coverUrl: null, action: { kind: 'finish-him' } },
      ]
      render(
        <Dice3D sides={sides} value={2} lockMotion faceArt={art} renderConfig={renderConfig} />,
      )
      stepFrames(1)
      const config = getDiceRenderConfigForSides(sides, renderConfig)
      const tile = tileOrigin(2, sides)

      expect(paths.every((path) => path.color === config.textColor)).toBe(true)
      expect(fills).toContainEqual(expect.objectContaining({
        color: config.backgroundColor, x: tile.x, y: tile.y,
      }))
      expect(borders.some((border) =>
        border.color === config.borderColor
        && border.x >= tile.x && border.x < tile.x + tile.size
        && border.y >= tile.y && border.y < tile.y + tile.size)).toBe(true)
    },
  )

  it('uses the typed action fallback when WebGL is unavailable', () => {
    webglState.fail = true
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
})
