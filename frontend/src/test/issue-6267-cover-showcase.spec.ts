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
 * Issues #6515/#6870/#7225: the creator-only showcase wall in the idle Roll
 * workspace.
 *
 * A bounded synthetic Roll page supplies the authenticated showcase
 * projection (six, seven and fifteen distinct creator covers). The wall paints only
 * the active creator's rated covers and never requests the generic ambient
 * pool.
 */
function rollCoverUrl(issueId: number): string {
  return `https://cdn.example.test/covers/${issueId}.svg`
}

function makeRollShowcaseResponse(mikeCoverCount = 6) {
  const scene = (
    creatorKey: string,
    displayName: string,
    averageRating: number,
    ratingsCount: number,
    issueBase: number,
    seriesTitle: string,
    scoreFor: (index: number) => number,
    issueCount: number,
    creditedRoles: string[],
  ) => ({
    canonical_creator_key: creatorKey,
    display_name: displayName,
    average_rating: averageRating,
    ratings_count: ratingsCount,
    credited_roles: creditedRoles,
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
      scene('creator:9', 'Mike Chiarello', 9.2, 14, 101, 'Daredevil', (index) => 9.5 - index * 0.2, mikeCoverCount, ['writer', 'artist']),
      scene('creator:2', 'Jeff Lemire', 7.1, 20, 201, 'Animal Man', (index) => 7.5 - index * 0.1, 15, ['writer']),
    ],
    fallback: { issues: [] },
    seed: 1,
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

/** Tile geometry plus each committed tile's current image source. */
async function readWallTiles(page: Page): Promise<WallTile[]> {
  return page.evaluate(() => {
    const canvas = document.querySelector(
      '[data-testid="creator-showcase-wall"] [data-testid="ambient-cover-canvas"]',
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
  test('desktop idle Roll paints the creator-only wall behind a fixed die', async ({ page }, testInfo) => {
    const showcaseRequests = countShowcaseRequests(page)
    const ambientRequests = countAmbientPoolRequests(page)
    const bootstrapRequests: string[] = []
    page.on('request', (request) => {
      if (request.url().includes('/roll/bootstrap')) bootstrapRequests.push(request.url())
    })
    const coverRequests = await installCoverRoutes(page)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
    })

    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.getByRole('group', { name: 'Mike Chiarello' })).toBeAttached()
    const meta = wall.getByTestId('creator-showcase-meta')
    await expect(meta).toContainText('Mike Chiarello · Writer / Artist')
    await expect(meta).toContainText('Avg 9.2/5 · 14 rated comics')
    await expect(meta).toContainText('Your ratings of these comics')
    const issueList = wall.getByTestId('creator-showcase-issue-list')
    await expect(issueList).toContainText('Daredevil #1, rated 9.5')
    await expect(issueList.locator('li')).toHaveCount(6)

    const canvas = wall.getByTestId('ambient-cover-canvas')
    await expect(canvas).toHaveAttribute('data-state', 'ready')
    await expect.poll(async () => (await readWallTiles(page)).length).toBeGreaterThan(6)
    const tiles = await readWallTiles(page)
    expect(tiles.length).toBeLessThanOrEqual(64)
    expect(tiles.every((tile) => /\/covers\/10[1-6]\.svg$/.test(tile.src))).toBe(true)
    expect(new Set(tiles.slice(0, 6).map((tile) => tile.src)).size).toBe(6)
    expect(new Set(tiles.map((tile) => tile.src)).size).toBe(6)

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

    const dieBefore = await page.locator('#main-die-3d').boundingBox()
    const controls = [
      wall.getByTestId('showcase-prev'),
      wall.getByTestId('showcase-toggle'),
      wall.getByTestId('showcase-next'),
    ]
    const before = await Promise.all(controls.map((control) => control.boundingBox()))
    await expect(meta).toHaveCSS('width', '1px')
    await expect(meta).toHaveCSS('height', '1px')
    const foreground = before.map((box, index) => ({ id: 100 + index, x: box?.x ?? 0, y: box?.y ?? 0, width: box?.width ?? 0, height: box?.height ?? 0 }))
    for (const box of foreground) {
      for (const other of reserved) expect(intersects(box, other)).toBe(false)
    }

    await controls[2]!.click()
    await expect(wall.getByRole('group', { name: 'Jeff Lemire' })).toBeAttached()
    await expect(wall.getByRole('group', { name: 'Mike Chiarello' })).toHaveCount(0)
    await expect(meta).toContainText('Jeff Lemire · Writer')
    await expect(meta).toContainText('Avg 7.1/5 · 20 rated comics')
    await expect(issueList).toContainText('Animal Man #1, rated 7.5')
    await expect(issueList).not.toContainText('Daredevil')
    await expect.poll(async () =>
      (await readWallTiles(page)).every((tile) => /\/covers\/(20[1-9]|21[0-5])\.svg$/.test(tile.src)),
    ).toBe(true)
    const after = await Promise.all(controls.map((control) => control.boundingBox()))
    expect(after).toEqual(before)
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)

    await controls[0]!.click()
    await expect(wall.getByRole('group', { name: 'Mike Chiarello' })).toBeAttached()
    await expect(meta).toContainText('Avg 9.2/5 · 14 rated comics')
    await expect(issueList).toContainText('Daredevil #1, rated 9.5')
    await expect(issueList).not.toContainText('Animal Man')
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)

    await page.waitForTimeout(1500)
    expect(showcaseRequests).toHaveLength(1)
    expect(ambientRequests).toEqual([])
    expect(bootstrapRequests).toHaveLength(0)
    expect(coverRequests.every((url) => /\/covers\/(10[1-6]|20[1-9]|21[0-5])\.svg$/.test(url))).toBe(true)

    await testInfo.attach('roll-idle-showcase-1440', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
  })

  test('rolling keeps the wall painted while suspending rotation, and rating takes it out of sight', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')

    await page.locator('#main-die-3d').click()
    await expect(page.locator('#main-die-3d')).toHaveAttribute('aria-busy', 'true')
    await expect(wall).toBeVisible()
    await expect(wall.getByTestId('ambient-cover-canvas')).toBeVisible()

    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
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
    await expect(wall.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
    await expect.poll(async () => (await readWallTiles(page)).length).toBeGreaterThan(4)
    await expect(wall.getByRole('group', { name: 'Mike Chiarello' })).toBeAttached()
    await assertNoHorizontalOverflow(page)

    const dieBefore = await page.locator('#main-die-3d').boundingBox()
    await wall.getByTestId('showcase-next').click()
    await expect(wall.getByRole('group', { name: 'Jeff Lemire' })).toBeAttached()
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)
    await assertNoHorizontalOverflow(page)
    expect(showcaseRequests.length).toBeGreaterThan(0)
    expect(ambientRequests).toEqual([])
  })

  test('compact desktop still paints the full wall with no spare-width requirement (#6870)', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 800, height: 600 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
    })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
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
    await expect(wall.getByTestId('ambient-cover-canvas')).toHaveCount(0)
    await expect(wall.locator('[data-testid="ambient-cover-tile"]')).toHaveCount(0)
    await expect(wall.getByTestId('creator-showcase-meta')).toHaveCount(0)
    await expect(page.getByTestId('roll-stage-backdrop')).toBeVisible()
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
    await expect(wall.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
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

test.describe('Ready stage creator attribution (#7537)', () => {
  test.use({ video: 'on' })

  for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
    test(`keeps the artwork but no creator card during a delayed roll at ${viewport.width}px`, async ({ page }) => {
      await installCoverRoutes(page)
      await page.route('**/api/v2/roll/offer', async (route) => {
        // Simulate real offer latency, then use the existing deterministic fixture.
        if (route.request().method() === 'POST') {
          await new Promise<void>((resolve) => setTimeout(resolve, 2000))
        }
        await route.fallback()
      })
      await openRollPage(page, viewport, { value: 20 }, { showcase: makeRollShowcaseResponse() })
      const wall = page.getByTestId('creator-showcase-wall')
      const artwork = wall.getByTestId('ambient-cover-canvas')
      const credit = wall.getByRole('group', { name: 'Mike Chiarello' })
      await expect(artwork).toBeVisible()
      await expect(credit).toHaveCSS('width', '1px')
      await expect(credit).toHaveCSS('height', '1px')
      await expect(credit.getByRole('link')).toHaveCount(0)
      const offer = page.waitForRequest((request) =>
        request.method() === 'POST' && new URL(request.url()).pathname === '/api/v2/roll/offer',
      )
      await page.locator('#main-die-3d').click()
      await offer
      await expect(page.locator('#main-die-3d')).toHaveAttribute('aria-busy', 'true')
      await expect(artwork).toBeVisible()
      await expect(credit).toHaveCSS('width', '1px')
      await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    })
  }
})
