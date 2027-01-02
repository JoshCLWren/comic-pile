/**
 * Issue #6865: the ambient cover canvas fixture.
 *
 * The devtools fixture page renders the real AmbientCoverCanvas over a
 * centred foreground panel. Cover art is intercepted at
 * `/__ambient-canvas-art/*.svg`, so no network or owner data is involved.
 * The images are held behind a test-controlled gate while the foreground
 * layout is measured, then released: proving the tiles arriving cannot move
 * the foreground (no layout shift) rather than merely hoping they do not.
 */
import { expect, test, type Page } from '@playwright/test'

const GAP = 6
const TOLERANCE = 1.5
const MAX_TILES = 64

interface Rect {
  x: number
  y: number
  width: number
  height: number
  right: number
  bottom: number
}

interface CanvasGeometry {
  canvas: Rect
  tiles: Rect[]
  imageCount: number
  pendingVisibleImages: number
  pointerEvents: string
  scrollWidth: number
  scrollHeight: number
  viewportWidth: number
  viewportHeight: number
}

function svgFor(url: string): string {
  const match = url.match(/cover-(\d+)\.svg/)
  const index = match ? Number(match[1]) : 1
  const hue = (index * 47) % 360
  return (
    `<svg xmlns="http://www.w3.org/2000/svg" width="120" height="180" viewBox="0 0 120 180">` +
    `<rect width="120" height="180" fill="hsl(${hue} 65% 45%)"/>` +
    `<text x="10" y="100" font-size="28" fill="white">${index}</text></svg>`
  )
}

async function readGeometry(page: Page): Promise<CanvasGeometry> {
  return page.evaluate(() => {
    const canvasElement = document.querySelector('[data-testid="ambient-cover-canvas"]')
    if (!canvasElement) throw new Error('ambient canvas missing')
    const toRect = (rect: DOMRect): Rect => ({
      x: rect.x,
      y: rect.y,
      width: rect.width,
      height: rect.height,
      right: rect.right,
      bottom: rect.bottom,
    })
    const tileElements = Array.from(
      document.querySelectorAll('[data-testid="ambient-cover-tile"]'),
    )
    const images = Array.from(canvasElement.querySelectorAll('img'))
    const pendingVisibleImages = images.filter((image) => {
      const rect = image.getBoundingClientRect()
      const intersectsViewport =
        rect.width > 0 &&
        rect.height > 0 &&
        rect.bottom > 0 &&
        rect.right > 0 &&
        rect.x < window.innerWidth &&
        rect.y < window.innerHeight
      return intersectsViewport && !(image.complete && image.naturalWidth > 0)
    }).length
    return {
      canvas: toRect(canvasElement.getBoundingClientRect()),
      tiles: tileElements.map((element) => toRect(element.getBoundingClientRect())),
      imageCount: images.length,
      pendingVisibleImages,
      pointerEvents: getComputedStyle(canvasElement).pointerEvents,
      scrollWidth: document.documentElement.scrollWidth,
      scrollHeight: document.documentElement.scrollHeight,
      viewportWidth: window.innerWidth,
      viewportHeight: window.innerHeight,
    }
  })
}

/**
 * Tile rectangles must cover the whole canvas in both axes, allowing only the
 * 6px gutters between neighbours: every row band spans the full width and
 * every column band spans the full height, with no blank bank anywhere.
 */
function assertCanvasCovered(geometry: CanvasGeometry): void {
  const { canvas, tiles } = geometry
  expect(tiles.length).toBeGreaterThan(0)
  expect(tiles.length).toBeLessThanOrEqual(MAX_TILES)
  expect(geometry.imageCount).toBe(tiles.length)

  for (const tile of tiles) {
    expect(Math.abs(tile.width / tile.height - 2 / 3)).toBeLessThan(0.02)
    // No horizontal overflow: tiles fit exactly between the canvas edges.
    expect(tile.x).toBeGreaterThanOrEqual(canvas.x - TOLERANCE)
    expect(tile.right).toBeLessThanOrEqual(canvas.right + TOLERANCE)
  }

  const rowsByTop = new Map<number, Rect[]>()
  for (const tile of tiles) {
    const key = Math.round(tile.y)
    const row = rowsByTop.get(key) ?? []
    row.push(tile)
    rowsByTop.set(key, row)
  }
  const rows = Array.from(rowsByTop.values())
    .map((row) => row.sort((a, b) => a.x - b.x))
    .sort((a, b) => a[0].y - b[0].y)

  let previousBottom: number | null = null
  for (const row of rows) {
    const bandBottom = Math.max(...row.map((tile) => tile.bottom))
    // Each row band is a full-width bank (gutters only between tiles)…
    expect(row[0].x).toBeLessThanOrEqual(canvas.x + TOLERANCE)
    expect(row[row.length - 1].right).toBeGreaterThanOrEqual(canvas.right - TOLERANCE)
    for (let index = 1; index < row.length; index += 1) {
      const gap = row[index].x - row[index - 1].right
      expect(gap).toBeGreaterThanOrEqual(-TOLERANCE)
      expect(gap).toBeLessThanOrEqual(GAP + TOLERANCE)
    }
    if (previousBottom !== null) {
      const verticalGap = row[0].y - previousBottom
      expect(verticalGap).toBeGreaterThanOrEqual(-TOLERANCE)
      expect(verticalGap).toBeLessThanOrEqual(GAP + TOLERANCE)
    }
    // …and the bands together cover the canvas vertically (bleed included).
    expect(row[0].y).toBeLessThan(canvas.bottom)
    expect(bandBottom).toBeGreaterThan(canvas.y)
    previousBottom = bandBottom
  }
  expect(rows[0][0].y).toBeLessThanOrEqual(canvas.y + TOLERANCE)
  const bottom = previousBottom
  if (bottom === null) throw new Error('expected at least one row band')
  expect(bottom).toBeGreaterThanOrEqual(canvas.bottom - TOLERANCE)
}

async function loadFixtureWithHeldArt(page: Page): Promise<{ artRequests: () => number }> {
  let requests = 0
  let releaseArt: () => void = () => undefined
  const artGate = new Promise<void>((resolve) => {
    releaseArt = resolve
  })
  await page.route('**/__ambient-canvas-art/*.svg', async (route) => {
    requests += 1
    await artGate
    await route.fulfill({
      status: 200,
      contentType: 'image/svg+xml',
      body: svgFor(route.request().url()),
    })
  })

  const navigation = page.goto('/ambient-canvas.html')
  const action = page.getByTestId('ambient-fixture-action')
  await expect(action).toBeVisible()
  await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
  // A late web font also moves the control, so settle fonts before measuring.
  await page.evaluate(async () => {
    await document.fonts.ready
  })
  const before = await action.boundingBox()
  expect(before).not.toBeNull()

  releaseArt()
  await navigation
  await expect
    .poll(async () => (await readGeometry(page)).pendingVisibleImages)
    .toBe(0)

  const after = await action.boundingBox()
  expect(after).not.toBeNull()
  if (!before || !after) throw new Error('foreground action missing')
  // Images arriving must not shift the foreground: same box within 1px.
  expect(Math.abs(after.x - before.x)).toBeLessThanOrEqual(1)
  expect(Math.abs(after.y - before.y)).toBeLessThanOrEqual(1)
  expect(Math.abs(after.width - before.width)).toBeLessThanOrEqual(1)
  expect(Math.abs(after.height - before.height)).toBeLessThanOrEqual(1)

  return { artRequests: () => requests }
}

async function assertFilledFixture(page: Page): Promise<void> {
  const canvas = page.getByTestId('ambient-cover-canvas')
  await expect(canvas).toHaveAttribute('data-state', 'ready')
  await expect(canvas).toHaveAttribute('aria-hidden', 'true')

  const geometry = await readGeometry(page)
  expect(geometry.pointerEvents).toBe('none')
  expect(geometry.canvas.width).toBeLessThanOrEqual(geometry.viewportWidth + TOLERANCE)
  expect(geometry.scrollWidth).toBeLessThanOrEqual(geometry.viewportWidth + 1)
  expect(geometry.scrollHeight).toBeLessThanOrEqual(geometry.viewportHeight + 1)
  assertCanvasCovered(geometry)

  const images = page.locator('[data-testid="ambient-cover-canvas"] img')
  const imageCount = await images.count()
  expect(imageCount).toBeGreaterThan(0)
  expect(imageCount).toBeLessThanOrEqual(MAX_TILES)
  for (let index = 0; index < imageCount; index += 1) {
    const image = images.nth(index)
    await expect(image).toHaveAttribute('loading', 'lazy')
    await expect(image).toHaveAttribute('fetchpriority', 'low')
  }

  // The canvas is pointer-inert, so the foreground control stays clickable.
  await page.getByTestId('ambient-fixture-action').click()
  await expect(page.getByTestId('ambient-fixture-clicks')).toHaveText('1')
}

test.describe('ambient cover canvas fixture (#6865)', () => {
  test('covers a desktop viewport with bounded tiles and a clickable foreground', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 })
    const { artRequests } = await loadFixtureWithHeldArt(page)
    await assertFilledFixture(page)
    expect(artRequests()).toBeGreaterThan(0)
    expect(artRequests()).toBeLessThanOrEqual(MAX_TILES)
  })

  test('covers a mobile viewport with bounded tiles and a clickable foreground', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 390, height: 844 })
    const { artRequests } = await loadFixtureWithHeldArt(page)
    await assertFilledFixture(page)
    expect(artRequests()).toBeGreaterThan(0)
    expect(artRequests()).toBeLessThanOrEqual(MAX_TILES)
  })

  test('quietly falls back to the theme background when there is no cover data', async ({
    page,
  }) => {
    await page.setViewportSize({ width: 1280, height: 800 })
    let requests = 0
    await page.route('**/__ambient-canvas-art/*.svg', async (route) => {
      requests += 1
      await route.fulfill({
        status: 200,
        contentType: 'image/svg+xml',
        body: svgFor(route.request().url()),
      })
    })

    await page.goto('/ambient-canvas.html?empty=1')
    const canvas = page.getByTestId('ambient-cover-canvas')
    await expect(canvas).toHaveAttribute('data-state', 'empty')
    await expect(page.getByTestId('ambient-cover-tile')).toHaveCount(0)
    await expect(page.locator('[data-testid="ambient-cover-canvas"] img')).toHaveCount(0)
    expect(requests).toBe(0)

    await page.getByTestId('ambient-fixture-action').click()
    await expect(page.getByTestId('ambient-fixture-clicks')).toHaveText('1')
  })
})

test('connected wall fills the measured phone and desktop with distinct covers (#6868)', async ({ page }) => {
  const limits: number[] = []
  await page.route('**/api/v2/ambientCovers*', async route => {
    const query = new URL(route.request().url()).searchParams
    const offset = Number(query.get('page_token') ?? 0)
    const limit = Number(query.get('limit'))
    limits.push(limit)
    await route.fulfill({
      json: {
        items: Array.from({ length: limit }, (_, index) => ({
          issue_id: offset + index + 1,
          issue_number: String(offset + index + 1),
          image_url: `/__ambient-canvas-art/cover-${offset + index + 1}.svg`,
        })),
        next_page_token: String(offset + limit),
      },
    })
  })
  await page.route('**/__ambient-canvas-art/*.svg', route =>
    route.fulfill({ contentType: 'image/svg+xml', body: svgFor(route.request().url()) }),
  )
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/ambient-canvas.html?connected=1')
  await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
  const distinct = () => page.locator('[data-testid="ambient-cover-canvas"] img').evaluateAll(
    images => new Set(images.filter(image => image instanceof HTMLImageElement && image.naturalWidth > 0)
      .map(image => image.getAttribute('src'))).size,
  )
  for (const size of [{ width: 390, height: 844 }, { width: 1280, height: 800 }]) {
    await page.setViewportSize(size)
    await expect.poll(async () => {
      const grid = await readGeometry(page)
      return grid.canvas.width === size.width && grid.tiles.length > 24 &&
        grid.tiles.length === grid.imageCount && await distinct() === grid.tiles.length &&
        limits.reduce((sum, n) => sum + n, 0) === grid.tiles.length
    }).toBe(true)
    const grid = await readGeometry(page)
    assertCanvasCovered(grid)
    expect(grid.pointerEvents).toBe('none')
  }
  expect(limits.length).toBeLessThanOrEqual(4)
  await page.getByTestId('ambient-fixture-action').click()
  await expect(page.getByTestId('ambient-fixture-clicks')).toHaveText('1')
})
