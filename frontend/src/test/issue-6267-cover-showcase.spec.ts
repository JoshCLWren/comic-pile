// More and Reading Stats use the reader canvas, not a creator strip.
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { makeRollShowcaseResponse, installCoverRoutes } from './rollShowcaseFixtures'

async function assertNoHorizontalOverflow(page: import('@playwright/test').Page) {
  const overflow = await page.evaluate(() => {
    const el = document.documentElement
    return { scrollWidth: el.scrollWidth, clientWidth: el.clientWidth }
  })
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
}

test.describe('Scoped More and Reading Stats artwork (#6514)', () => {
})


/**
 * Issues #6515/#6870/#7225: the creator-only showcase wall in the idle Roll
 * workspace.
 *
 * A bounded synthetic Roll page supplies the authenticated showcase
 * projection (six, seven and fifteen distinct creator covers). The wall paints only
 * the active creator's rated covers and never requests the generic ambient
 * pool.
 */
interface WallTile {
  src: string
  x: number
  y: number
  width: number
  height: number
}

/** Tile geometry plus each committed tile's current image source. */
async function readWallTiles(page: Page): Promise<WallTile[]> {
  return page.evaluate(() => {
    const canvas = document.querySelector(
      '[data-testid="app-cover-wall"] [data-testid="ambient-cover-canvas"]',
    )
    const tiles = Array.from(canvas?.querySelectorAll('[data-testid="ambient-cover-tile"]') ?? [])
    return tiles.map((tile) => {
      const rect = tile.getBoundingClientRect()
      const images = Array.from(tile.querySelectorAll('img'))
      return {
        src: images[images.length - 1]?.getAttribute('src') ?? '',
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
      }
    })
  })
}

function countShowcaseRequests(page: Page): string[] {
  const requests: string[] = []
  page.on('request', (request) => {
    if (request.url().includes('/v2/creators/showcase')) requests.push(request.url())
  })
  return requests
}

function countAmbientPoolRequests(page: Page): string[] {
  const requests: string[] = []
  page.on('request', (request) => {
    if (request.url().includes('/v2/ambientCovers')) requests.push(request.url())
  })
  return requests
}

interface TileBox {
  id: number
  x: number
  y: number
  width: number
  height: number
}

function intersects(a: TileBox, b: TileBox): boolean {
  return a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

test.describe('Creator showcase wall on idle Roll (#6515/#6870/#7225)', () => {

  for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
    for (const cover of [
      { name: 'light', fill: '#f2e7c9', ink: '#1b1b1b' },
      { name: 'dark', fill: '#1e2a36', ink: '#ffffff' },
    ]) {
      test(`idle Roll at ${viewport.width}px keeps the creator credit readable over a ${cover.name} cover`, async ({ page }, testInfo) => {
        await installCoverRoutes(page, undefined, cover)
        await openRollPage(page, viewport, { value: 20 }, { showcase: makeRollShowcaseResponse() })
        const wall = page.getByTestId('creator-showcase-wall')
        await expect(wall).toBeVisible()
        await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
        const credit = wall.getByTestId('creator-showcase-credit')
        await expect(credit).toBeVisible()
        await expect(credit).toContainText('Mike Chiarello · Writer / Artist')
        const state = await credit.evaluate((element) => {
          const style = getComputedStyle(element)
          const match = /rgba?\(([^)]+)\)/.exec(style.backgroundColor)
          const channels = match ? match[1].split(',').map(Number) : []
          return {
            fontSize: Number.parseFloat(style.fontSize),
            alpha: channels.length === 4 ? channels[3] : 1,
            clippedWidth: element.scrollWidth - element.clientWidth,
          }
        })
        expect(state.fontSize).toBeGreaterThanOrEqual(13)
        expect(state.alpha).toBeGreaterThanOrEqual(0.85)
        expect(state.clippedWidth).toBeLessThanOrEqual(1)
        await assertNoHorizontalOverflow(page)
        await testInfo.attach(`creator-credit-${viewport.width}-${cover.name}`, {
          body: await page.screenshot(),
          contentType: 'image/png',
        })
      })
    }
  }

  test('rolling keeps the wall painted while suspending rotation, and rating takes it out of sight', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')

    await page.locator('#main-die-3d').click()
    await expect(page.locator('#main-die-3d')).toHaveAttribute('aria-busy', 'true')
    await expect(wall).toBeVisible()
    await expect(page.getByTestId('ambient-cover-canvas')).toBeVisible()

    await expect(page.getByTestId('read-offer')).toBeVisible({ timeout: 15000 })
    await expect(wall).toBeHidden()
  })

  test('phone Roll paints the wall behind the die with reachable controls (#6870)', async ({ page }) => {
    const showcaseRequests = countShowcaseRequests(page)
    const ambientRequests = countAmbientPoolRequests(page)
    await installCoverRoutes(page)
    await openRollPage(page, { width: 390, height: 844 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
    })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
    await expect.poll(async () => (await readWallTiles(page)).length).toBeGreaterThan(4)
    await expect(wall.getByRole('group', { name: 'Mike Chiarello' })).toBeAttached()
    await assertNoHorizontalOverflow(page)

    const dieBefore = await page.locator('#main-die-3d').boundingBox()
    await wall.getByTestId('showcase-browse').click()
    await expect(wall.getByRole('group', { name: 'Jeff Lemire' })).toBeAttached()
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)
    await assertNoHorizontalOverflow(page)
    expect(showcaseRequests.length).toBeGreaterThan(0)
    // #7799 mounts one shared ambient wall on every signed-in page, so the
    // global wall makes its own cover-pool read; the creator showcase still
    // must not issue extra ambient pool requests.
    expect(ambientRequests).toHaveLength(1)
  })

  test('compact desktop still paints the full wall with no spare-width requirement (#6870)', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 800, height: 600 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
    })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
    await expect.poll(async () => (await readWallTiles(page)).length).toBeGreaterThan(4)
    await expect(wall.getByRole('group', { name: 'Mike Chiarello' })).toBeAttached()
    await assertNoHorizontalOverflow(page)
  })

  test('empty showcase leaves a calm stage: painted section, no tiles, no caption, die untouched', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: { scenes: [], fallback: { issues: [] } },
    })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    await expect(page.locator('#main-die-3d')).toBeVisible()
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'empty')
    await expect(page.getByTestId('ambient-cover-tile')).toHaveCount(0)
    await expect(wall.getByTestId('creator-showcase-meta')).toHaveCount(0)
    await assertNoHorizontalOverflow(page)
  })

  test('a failed creator cover is backfilled from the same creator without changing creator', async ({
    page,
    allowExpectedBrowserFailures,
  }) => {
    // Seven covers leave six usable after one failure, at the exhibit floor.
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'covers/101.svg' })
    const coverRequests = await installCoverRoutes(page, 101)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(7),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
    await expect.poll(() => coverRequests.some((url) => url.includes('/covers/101.svg'))).toBe(true)
    await expect.poll(async () =>
      (await readWallTiles(page)).some((tile) => tile.src.includes('/covers/101.svg')),
    ).toBe(false)
    const tiles = await readWallTiles(page)
    expect(tiles.every((tile) => /\/covers\/10[2-7]\.svg$/.test(tile.src))).toBe(true)
    expect(new Set(tiles.map((tile) => tile.src)).size).toBe(6)
    await expect(wall.getByRole('group', { name: 'Mike Chiarello' })).toBeAttached()
    const issueList = wall.getByTestId('creator-showcase-issue-list')
    await expect(issueList.locator('li')).toHaveCount(6)
    await expect(issueList).toContainText('Daredevil #2, rated 9.3')
    await expect(issueList).not.toContainText('Daredevil #1')
    await expect(issueList).not.toContainText('Animal Man')
  })
})
