// More and Reading Stats use the reader canvas, not a creator strip.
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

async function assertNoHorizontalOverflow(page: import('@playwright/test').Page) {
  const overflow = await page.evaluate(() => {
    const el = document.documentElement
    return { scrollWidth: el.scrollWidth, clientWidth: el.clientWidth }
  })
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
}

test.describe('Scoped More and Reading Stats artwork (#6514)', () => {
  test('More and Reading Stats use scoped artwork without polling', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const showcaseRequests: string[] = []
    const comicVineRequests: string[] = []

    await page.route('**/api/v2/creators/showcase**', async (route) => {
      showcaseRequests.push(route.request().url())
      await route.fulfill({ json: { scenes: [], fallback: { issues: [] } } })
    })

    page.on('request', (req) => {
      const url = req.url()
      if (url.includes('comicvine') || url.includes('/api/v2/comicvine')) {
        comicVineRequests.push(url)
      }
    })

    // Keep the shared canvas mounted without loading real reader covers.
    await page.route('**/api/v2/ambientCovers**', route =>
      route.fulfill({ json: { items: [], next_page_token: null } }),
    )
    for (const viewport of [{ width: 1280, height: 900 }, { width: 390, height: 844 }]) {
      await page.setViewportSize(viewport)
      for (const [path, heading] of [['/more', 'More'], ['/reader-stats', 'Reading Stats']] as const) {
        await page.goto(path)
        await expect(page.getByRole('heading', { name: heading })).toBeVisible()
        const canvas = page.getByTestId('ambient-cover-canvas')
        await expect(canvas).toBeVisible()
        await expect(canvas).toHaveAttribute('data-state', 'empty')
        await expect(canvas).toHaveAttribute('aria-hidden', 'true')
        await expect(canvas.locator('a, button, [tabindex="0"]')).toHaveCount(0)
        await expect(page.getByTestId('creator-showcase-strip')).toHaveCount(0)
        await assertNoHorizontalOverflow(page)
        expect(showcaseRequests).toHaveLength(0)
      }
    }

    // No polling / no ComicVine API requests.
    await page.waitForTimeout(1500)
    expect(showcaseRequests).toHaveLength(0)
    expect(comicVineRequests).toEqual([])
  })
})

/**
 * Issues #6515/#6870: the shared showcase wall in the idle Roll workspace.
 *
 * A bounded synthetic Roll page supplies the authenticated showcase
 * projection (five spotlight covers for the first creator) plus a broad
 * ambient pool; the connected canvas fills the whole stage behind the die
 * from both. No owner data is read.
 */
function rollCoverUrl(issueId: number): string {
  return `https://cdn.example.test/covers/${issueId}.svg`
}

function makeRollShowcaseResponse(spotlightCount = 5) {
  const scene = (
    creatorKey: string,
    displayName: string,
    averageRating: number,
    ratingsCount: number,
    issueBase: number,
    seriesTitle: string,
    scoreFor: (index: number) => number,
    issueCount: number,
  ) => ({
    canonical_creator_key: creatorKey,
    display_name: displayName,
    average_rating: averageRating,
    ratings_count: ratingsCount,
    coverage: { status: 'complete', rated_issue_count: ratingsCount, unrated_attributed_issue_count: 0 },
    issues: Array.from({ length: issueCount }, (_, index) => ({
      issue_id: issueBase + index,
      issue_number: String(index + 1),
      thread_id: Math.floor(issueBase / 100),
      thread_title: seriesTitle,
      effective_rating: scoreFor(index),
      cover_url: rollCoverUrl(issueBase + index),
    })),
  })
  return {
    scenes: [
      // Disjoint art, issue scores and aggregate ratings so a scene swap is
      // observable in every one of them (#6515 acceptance). The first scene
      // spotlights five Chiarello covers among the broad ambient pool (#6870).
      scene('creator:9', 'Mike Chiarello', 9.2, 14, 101, 'Daredevil', (index) => 9.5 - index * 0.2, spotlightCount),
      scene('creator:2', 'Jeff Lemire', 7.1, 20, 201, 'Animal Man', (index) => 7.5 - index * 0.1, 8),
    ],
    fallback: { issues: [] },
  }
}

/** Broad ambient pool: 24 distinct covers beyond any one creator scene. */
function makeAmbientPool(count = 24, base = 301) {
  return {
    items: Array.from({ length: count }, (_, index) => ({
      issue_id: base + index,
      issue_number: String(index + 1),
      image_url: rollCoverUrl(base + index),
    })),
    next_page_token: null,
  }
}

interface WallTile {
  src: string
  x: number
  y: number
  width: number
  height: number
}

/** Tile geometry plus each tile's current image source, read in the browser. */
async function readWallTiles(page: Page): Promise<WallTile[]> {
  return page.evaluate(() => {
    const tiles = Array.from(document.querySelectorAll('[data-testid="ambient-cover-tile"]'))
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

async function installCoverRoutes(page: Page, failIssueId?: number): Promise<string[]> {
  const requests: string[] = []
  await page.route('**/covers/**', async (route) => {
    const url = route.request().url()
    requests.push(url)
    const issueId = Number(url.match(/covers\/(\d+)\.svg/)?.[1] ?? 0)
    if (issueId === failIssueId) {
      await route.fulfill({ status: 404, body: '' })
      return
    }
    await route.fulfill({
      status: 200,
      contentType: 'image/svg+xml',
      body: `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#334455"/><text x="20" y="160" fill="white" font-size="24">${issueId}</text></svg>`,
    })
  })
  return requests
}

function countShowcaseRequests(page: Page): string[] {
  const requests: string[] = []
  page.on('request', (request) => {
    if (request.url().includes('/v2/creators/showcase')) requests.push(request.url())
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

test.describe('Creator showcase wall on idle Roll (#6515/#6870)', () => {
  test('desktop idle Roll paints the full connected wall behind a fixed die', async ({ page }, testInfo) => {
    const showcaseRequests = countShowcaseRequests(page)
    const bootstrapRequests: string[] = []
    page.on('request', (request) => {
      if (request.url().includes('/roll/bootstrap')) bootstrapRequests.push(request.url())
    })
    const coverRequests = await installCoverRoutes(page)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
      ambientPool: makeAmbientPool(),
    })

    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.getByRole('link', { name: 'Mike Chiarello' })).toBeVisible()
    const issueList = wall.getByTestId('creator-showcase-issue-list')
    await expect(issueList).toContainText('Daredevil #1, rated 9.5')
    await expect(issueList.locator('li')).toHaveCount(5)

    // The retired 2×2 banks are gone: one connected canvas, no bank tiles.
    await expect(page.locator('[data-testid^="creator-showcase-bank"]')).toHaveCount(0)
    await expect(wall.locator('[data-showcase-issue-id]')).toHaveCount(0)
    const canvas = wall.getByTestId('ambient-cover-canvas')
    await expect(canvas).toHaveAttribute('data-state', 'ready')
    await expect.poll(async () => (await readWallTiles(page)).length).toBeGreaterThan(8)

    const tiles = await readWallTiles(page)
    expect(tiles.length).toBeLessThanOrEqual(64)
    const distinctSrcs = new Set(tiles.map((tile) => tile.src))
    // Five spotlight covers lead a broad pool-filled wall: far more distinct
    // covers than one creator scene, from both the scene and the pool.
    expect(distinctSrcs.size).toBeGreaterThanOrEqual(20)
    for (const id of [101, 102, 103, 104, 105]) {
      expect(tiles.some((tile) => tile.src.includes(`/covers/${id}.svg`))).toBe(true)
    }
    expect(tiles.some((tile) => tile.src.includes('/covers/301.svg'))).toBe(true)
    expect(tiles.some((tile) => tile.src.includes('/covers/324.svg'))).toBe(true)

    // The canvas covers the whole measured stage, behind the die included:
    // tiles span edge to edge with only the 6px gutters between neighbours.
    const stage = await page.getByTestId('roll-stage').boundingBox()
    expect(stage).not.toBeNull()
    const stageBox = stage!
    expect(Math.min(...tiles.map((tile) => tile.x))).toBeGreaterThanOrEqual(stageBox.x - 1.5)
    expect(Math.min(...tiles.map((tile) => tile.x))).toBeLessThanOrEqual(stageBox.x + 1.5)
    expect(Math.max(...tiles.map((tile) => tile.x + tile.width))).toBeLessThanOrEqual(stageBox.x + stageBox.width + 1.5)
    expect(Math.max(...tiles.map((tile) => tile.x + tile.width))).toBeGreaterThanOrEqual(stageBox.x + stageBox.width - 1.5)
    for (const tile of tiles) {
      expect(Math.abs(tile.width / tile.height - 2 / 3)).toBeLessThan(0.02)
      expect(tile.x).toBeGreaterThanOrEqual(stageBox.x - 1.5)
      expect(tile.x + tile.width).toBeLessThanOrEqual(stageBox.x + stageBox.width + 1.5)
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(1441)

    // The foreground band stays clear of the die, caption, candidate control
    // and die-ladder navigation; the canvas behind them is decorative.
    const die = await page.locator('#main-die-3d').boundingBox()
    expect(die).not.toBeNull()
    const dieBox = { id: -1, x: die?.x ?? 0, y: die?.y ?? 0, width: die?.width ?? 0, height: die?.height ?? 0 }
    const caption = await page.locator('.roll-dice-caption').boundingBox()
    const candidates = await page.getByTestId('roll-candidates-trigger').boundingBox()
    const navigation = await page.locator('#die-selector').boundingBox()
    const reserved = [
      dieBox,
      { id: -2, x: caption?.x ?? 0, y: caption?.y ?? 0, width: caption?.width ?? 0, height: caption?.height ?? 0 },
      { id: -3, x: candidates?.x ?? 0, y: candidates?.y ?? 0, width: candidates?.width ?? 0, height: candidates?.height ?? 0 },
      { id: -4, x: navigation?.x ?? 0, y: navigation?.y ?? 0, width: navigation?.width ?? 0, height: navigation?.height ?? 0 },
    ]

    // Controls keep their bounds while the scene swaps; the die stays fixed.
    const dieBefore = await page.locator('#main-die-3d').boundingBox()
    const controls = [
      wall.getByTestId('showcase-prev'),
      wall.getByTestId('showcase-toggle'),
      wall.getByTestId('showcase-next'),
    ]
    const before = await Promise.all(controls.map((control) => control.boundingBox()))
    const meta = await wall.getByTestId('creator-showcase-meta').boundingBox()
    const foreground = [
      ...before.map((box, index) => ({ id: 100 + index, x: box?.x ?? 0, y: box?.y ?? 0, width: box?.width ?? 0, height: box?.height ?? 0 })),
      { id: 200, x: meta?.x ?? 0, y: meta?.y ?? 0, width: meta?.width ?? 0, height: meta?.height ?? 0 },
    ]
    for (const box of foreground) {
      for (const other of reserved) expect(intersects(box, other)).toBe(false)
    }
    await controls[2]!.click()
    await expect(wall.getByRole('link', { name: 'Jeff Lemire' })).toBeVisible()
    await expect(wall.getByRole('link', { name: 'Mike Chiarello' })).toHaveCount(0)
    // The complete scene swaps together: creator link, personal average,
    // rated count and only the new creator's exact issue labels and scores.
    const sceneMeta = wall.getByTestId('creator-showcase-meta')
    await expect(sceneMeta).toContainText('Avg 7.1/5')
    await expect(sceneMeta).toContainText('20 rated')
    await expect(issueList).toContainText('Animal Man #1, rated 7.5')
    await expect(issueList).not.toContainText('Daredevil')
    await expect.poll(async () =>
      (await readWallTiles(page)).some((tile) => tile.src.includes('/covers/201.svg')),
    ).toBe(true)
    const after = await Promise.all(controls.map((control) => control.boundingBox()))
    expect(after).toEqual(before)
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)

    // Previous returns the first complete scene with the die still fixed.
    await controls[0]!.click()
    await expect(wall.getByRole('link', { name: 'Mike Chiarello' })).toBeVisible()
    await expect(sceneMeta).toContainText('Avg 9.2/5')
    await expect(sceneMeta).toContainText('14 rated')
    await expect(issueList).toContainText('Daredevil #1, rated 9.5')
    await expect(issueList).not.toContainText('Animal Man')
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)

    // One bounded showcase read, no polling and no retired Bootstrap read;
    // the wall loads the spotlight and pool covers it paints (#6870).
    await page.waitForTimeout(1500)
    expect(showcaseRequests).toHaveLength(1)
    expect(bootstrapRequests).toHaveLength(0)
    expect(new Set(coverRequests).size).toBeGreaterThanOrEqual(20)

    await testInfo.attach('roll-idle-showcase-1440', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
  })

  test('rolling keeps the wall painted while suspending rotation, and rating takes it out of sight', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
      ambientPool: makeAmbientPool(),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')

    // Rolling suspends the slideshow and background transitions but keeps
    // the wall painted around the die: the stage must not blank out during
    // a roll (#6936), and the painted tiles stay frozen in place.
    await page.locator('#main-die-3d').click()
    await expect(page.locator('#main-die-3d')).toHaveAttribute('aria-busy', 'true')
    await expect(wall).toBeVisible()
    await expect(wall.getByTestId('ambient-cover-canvas')).toBeVisible()

    // The rating workspace keeps the wall out of sight either way: unmounted
    // with the stage (the #6045 rating composition) or display:none.
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    await expect(wall).toBeHidden()
  })

  test('phone Roll paints the wall behind the die with reachable controls (#6870)', async ({ page }) => {
    const showcaseRequests = countShowcaseRequests(page)
    await installCoverRoutes(page)
    await openRollPage(page, { width: 390, height: 844 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
      ambientPool: makeAmbientPool(),
    })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
    await expect.poll(async () => (await readWallTiles(page)).length).toBeGreaterThan(4)
    await expect(wall.getByRole('link', { name: 'Mike Chiarello' })).toBeVisible()
    await assertNoHorizontalOverflow(page)

    // The die keeps its bounds and the controls stay reachable on a phone.
    const dieBefore = await page.locator('#main-die-3d').boundingBox()
    await wall.getByTestId('showcase-next').click()
    await expect(wall.getByRole('link', { name: 'Jeff Lemire' })).toBeVisible()
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)
    await assertNoHorizontalOverflow(page)
    expect(showcaseRequests.length).toBeGreaterThan(0)
  })

  test('compact desktop still paints the full wall with no spare-width requirement (#6870)', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 800, height: 600 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
      ambientPool: makeAmbientPool(),
    })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
    await expect.poll(async () => (await readWallTiles(page)).length).toBeGreaterThan(4)
    await expect(wall.getByRole('link', { name: 'Mike Chiarello' })).toBeVisible()
    await assertNoHorizontalOverflow(page)
  })

  test('empty pools leave a calm stage: painted section, no tiles, no caption, die untouched', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: { scenes: [], fallback: { issues: [] } },
      ambientPool: { items: [], next_page_token: null },
    })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    await expect(page.locator('#main-die-3d')).toBeVisible()
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'empty')
    await expect(wall.locator('[data-testid="ambient-cover-tile"]')).toHaveCount(0)
    await expect(wall.getByTestId('creator-showcase-meta')).toHaveCount(0)
    await assertNoHorizontalOverflow(page)
  })

  test('five spotlight covers lead a pool-filled wall without borrowing another creator', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(5),
      ambientPool: makeAmbientPool(),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.getByTestId('creator-showcase-issue-list').locator('li')).toHaveCount(5)
    await expect.poll(async () => (await readWallTiles(page)).length).toBeGreaterThan(5)
    const tiles = await readWallTiles(page)
    // The wall is never same-creator-only: the five spotlight covers are
    // prioritized among tiles the broad pool fills (#6870).
    for (const id of [101, 102, 103, 104, 105]) {
      expect(tiles.some((tile) => tile.src.includes(`/covers/${id}.svg`))).toBe(true)
    }
    expect(new Set(tiles.map((tile) => tile.src)).size).toBeGreaterThanOrEqual(20)
    await expect(wall.getByRole('link', { name: 'Mike Chiarello' })).toBeVisible()
    await expect(wall.getByTestId('creator-showcase-issue-list')).not.toContainText('Animal Man')
  })

  test('a failed pool cover is dropped and backfilled without repeating art or changing creator', async ({
    page,
    allowExpectedBrowserFailures,
  }) => {
    // The broken pool cover's 404 is the behavior under test, not page noise.
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'covers/310.svg' })
    const coverRequests = await installCoverRoutes(page, 310)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
      ambientPool: makeAmbientPool(),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
    // The broken pool tile is removed and its slot backfilled from the pool;
    // the creator caption and exact-issue list are untouched.
    await expect.poll(() => coverRequests.some((url) => url.includes('/covers/310.svg'))).toBe(true)
    await expect.poll(async () =>
      (await readWallTiles(page)).some((tile) => tile.src.includes('/covers/310.svg')),
    ).toBe(false)
    const tiles = await readWallTiles(page)
    expect(new Set(tiles.map((tile) => tile.src)).size).toBeGreaterThanOrEqual(20)
    await expect(wall.getByRole('link', { name: 'Mike Chiarello' })).toBeVisible()
    await expect(wall.getByTestId('creator-showcase-issue-list')).toContainText('Daredevil #1, rated 9.5')
    await expect(wall.getByTestId('creator-showcase-issue-list')).not.toContainText('Animal Man')
  })
})
