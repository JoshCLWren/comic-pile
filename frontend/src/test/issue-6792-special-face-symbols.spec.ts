/**
 * Issue #6792: typed special faces (Roll Again, Deep Cut, Finish Him!) are
 * painted into the real dice atlas on the existing playground. This spec
 * records the actual 2D atlas strokes in Chromium, proves each action lands on
 * its exact physical tile, and preserves a screenshot per type.
 */
import { expect, test, type Page } from '@playwright/test'
import path from 'node:path'

test.use({ viewport: { width: 1200, height: 900 }, deviceScaleFactor: 1 })

const TILE = 256
const D6_COLS = 3
const ACTION_CASES = [
  { face: 3, kind: 'deep-cut', label: 'Deep Cut' },
  { face: 4, kind: 'finish-him', label: 'Finish Him!' },
  { face: 5, kind: 'roll-again', label: 'Roll Again' },
] as const

interface AtlasStroke {
  style: string
  points: Array<[number, number]>
}

declare global {
  interface Window {
    __diceAtlasStrokes?: AtlasStroke[]
  }
}

async function installAtlasStrokeRecorder(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const strokes: AtlasStroke[] = []
    window.__diceAtlasStrokes = strokes
    let current: Array<[number, number]> = []
    const proto = CanvasRenderingContext2D.prototype
    const beginPath = proto.beginPath
    const moveTo = proto.moveTo
    const lineTo = proto.lineTo
    const stroke = proto.stroke
    proto.beginPath = function () {
      current = []
      return beginPath.call(this)
    }
    proto.moveTo = function (x: number, y: number) {
      current.push([x, y])
      return moveTo.call(this, x, y)
    }
    proto.lineTo = function (x: number, y: number) {
      current.push([x, y])
      return lineTo.call(this, x, y)
    }
    // The DOM lib types stroke as requiring a Path2D; the browser call needs
    // no argument to stroke the current path, so invoke it through a typed
    // zero-argument interface instead of Reflect.apply.
    interface StrokeInvoker {
      call(thisArg: CanvasRenderingContext2D): void
    }
    proto.stroke = function () {
      strokes.push({ style: String(this.strokeStyle), points: current.slice() })
      const invokeStroke: StrokeInvoker = stroke
      invokeStroke.call(this)
    }
  })
}

async function openActionFixture(page: Page, face: number) {
  await page.goto(`/dice-playground.html?fixture=actions&sides=6&face=${face}&pool=full&stage=large`)
  const dieRoot = page.locator('[data-testid="dice-playground-canvas"] .dice-3d[data-art-ready]')
  await expect(dieRoot).toHaveAttribute('data-art-ready', 'true')
  await expect(dieRoot.locator('canvas')).toBeVisible()
  return dieRoot
}

test('typed action symbols are painted on their exact physical d6 faces', async ({ page }) => {
  await installAtlasStrokeRecorder(page)
  const dieRoot = await openActionFixture(page, 3)

  const strokes = await page.evaluate(() => window.__diceAtlasStrokes ?? [])
  const symbolStrokes = strokes.filter((stroke) => stroke.points.length > 1)
  expect(symbolStrokes.length).toBeGreaterThanOrEqual(ACTION_CASES.length)
  expect(new Set(symbolStrokes.map((stroke) => stroke.style))).toEqual(new Set(['#111111']))

  const tiles = new Set<string>()
  for (const stroke of symbolStrokes) {
    const xs = stroke.points.map(([x]) => x)
    const ys = stroke.points.map(([, y]) => y)
    const [minX, maxX, minY, maxY] = [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)]
    const col = Math.floor(minX / TILE)
    const row = Math.floor(minY / TILE)
    expect(maxX).toBeLessThanOrEqual((col + 1) * TILE)
    expect(maxY).toBeLessThanOrEqual((row + 1) * TILE)
    tiles.add(`${col},${row}`)
  }
  const expectedTiles = new Set([3, 4, 5, 6].map((face) => {
    return `${(face - 1) % D6_COLS},${Math.floor((face - 1) / D6_COLS)}`
  }))
  expect(tiles).toEqual(expectedTiles)

  for (const entry of ACTION_CASES) {
    await openActionFixture(page, entry.face)
    const identity = page.getByTestId('fixture-identity')
    await expect(identity).toHaveAttribute('data-face-state', 'action')
    await expect(identity).toHaveAttribute('data-action-kind', entry.kind)
    await expect(identity).toContainText(entry.label)
    await dieRoot.screenshot({
      path: path.resolve(process.cwd(), '../docs/evidence', `issue-6792-d6-face-${entry.face}-${entry.kind}.png`),
    })
  }
})
