/**
 * Issue #6514: Reader Stats strip; More now uses the reader canvas (#6872).
 * Issue #6515: the same showcase as the creator cover wall on idle desktop
 * Roll (implementation merged via #6701; the wall describe block below is
 * the Chromium acceptance evidence for its placement, scene-swap and
 * responsive/no-request criteria).
 *
 * Verifies the compact strip renders at mobile and desktop widths with no
 * horizontal overflow, only slideshow controls are focusable, and the page
 * makes one showcase request per visit with no polling and no ComicVine API
 * request.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const SHOWCASE_PATH = '/api/v2/creators/showcase'

function makeShowcaseResponse() {
  const cover =
    'data:image/svg+xml;utf8,' +
    encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#445566"/><text x="20" y="160" fill="white" font-size="24">Cover</text></svg>')
  return {
    scenes: [
      {
        canonical_creator_key: 'creator:1',
        display_name: 'Grant Morrison',
        average_rating: 8.4,
        ratings_count: 12,
        coverage: { status: 'complete', rated_issue_count: 12, unrated_attributed_issue_count: 0 },
        issues: [
          { issue_id: 101, issue_number: '1', thread_id: 10, thread_title: 'Batman: The Long Halloween', effective_rating: 9.0, cover_url: cover },
          { issue_id: 102, issue_number: '2', thread_id: 10, thread_title: 'Batman', effective_rating: 8.0, cover_url: cover + '&2' },
          { issue_id: 103, issue_number: '3', thread_id: 10, thread_title: 'Batman', effective_rating: 8.5, cover_url: cover + '&3' },
        ],
      },
      {
        canonical_creator_key: 'creator:2',
        display_name: 'Jeff Lemire',
        average_rating: 7.1,
        ratings_count: 20,
        coverage: { status: 'complete', rated_issue_count: 20, unrated_attributed_issue_count: 0 },
        issues: [
          { issue_id: 201, issue_number: '5', thread_id: 20, thread_title: 'Animal Man', effective_rating: 7.5, cover_url: cover + '&4' },
        ],
      },
    ],
    fallback: { issues: [] },
  }
}

async function assertNoHorizontalOverflow(page: import('@playwright/test').Page) {
  const overflow = await page.evaluate(() => {
    const el = document.documentElement
    return { scrollWidth: el.scrollWidth, clientWidth: el.clientWidth }
  })
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
}

/**
 * #6514 compact layout: the active issue title and its score each own a
 * vertical slot. A wrapping title must never overlap the score below it.
 */
async function assertCompactLayout(page: import('@playwright/test').Page) {
  const strip = page.getByTestId('creator-showcase-strip')
  const title = strip.getByTestId('showcase-issue-title').filter({ visible: true }).first()
  const score = strip.getByTestId('showcase-issue-score').filter({ visible: true }).first()
  await expect(title).toBeVisible()
  await expect(score).toBeVisible()
  await expect(score).toContainText('Rated')

  const [titleBox, scoreBox] = await Promise.all([title.boundingBox(), score.boundingBox()])
  expect(titleBox).not.toBeNull()
  expect(scoreBox).not.toBeNull()
  if (titleBox && scoreBox) {
    expect(titleBox.y + titleBox.height).toBeLessThanOrEqual(scoreBox.y + 1)
  }
}

async function assertOnlyControlsFocusable(page: import('@playwright/test').Page) {
  const focusable = await page.locator('[data-testid="creator-showcase-strip"]').evaluate((root) => {
    const nodes = Array.from(root.querySelectorAll<HTMLElement>('a,button,input,select,textarea,[tabindex]'))
    return nodes
      .filter((el) => !el.hasAttribute('disabled') && el.tabIndex !== -1)
      .map((el) => ({
        tag: el.tagName.toLowerCase(),
        label: el.getAttribute('aria-label') || el.textContent?.trim() || '',
      }))
  })
  expect(focusable.length).toBeGreaterThan(0)
  for (const el of focusable) {
    if (el.tag === 'a') {
      // The creator link is meaningful foreground navigation, not decoration.
      expect(el.label).toBe('Grant Morrison')
      continue
    }
    expect(el.tag).toBe('button')
    expect(el.label).toMatch(/Previous creator|Next creator|Pause slideshow|Play slideshow/)
  }
}

test.describe('Creator showcase strip (#6514)', () => {
  test('More and Reading Stats use scoped artwork without polling', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const showcaseRequests: string[] = []
    const comicVineRequests: string[] = []
    const allRequests: string[] = []

    await page.route('**/api/v2/creators/showcase**', async (route) => {
      showcaseRequests.push(route.request().url())
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(makeShowcaseResponse()),
      })
    })

    page.on('request', (req) => {
      const url = req.url()
      allRequests.push(url)
      if (url.includes('comicvine') || url.includes('/api/v2/comicvine')) {
        comicVineRequests.push(url)
      }
    })

    // More must not fetch real provider art in this route-level smoke test.
    await page.route('**/api/v2/ambientCovers**', route =>
      route.fulfill({ json: { items: [], next_page_token: null } }),
    )
    // Visit 1: More (desktop)
    await page.setViewportSize({ width: 1280, height: 900 })
    await page.goto('/more')
    await expect(page.getByRole('heading', { name: 'More' })).toBeVisible()
    await expect(page.getByTestId('creator-showcase-strip')).toHaveCount(0)
    await expect(page.getByTestId('ambient-cover-canvas')).toBeVisible()
    await assertNoHorizontalOverflow(page)
    expect(showcaseRequests).toHaveLength(0)

    // Visit 2: Reader Stats (desktop) - full navigation counts as a visit
    await page.goto('/reader-stats')
    await expect(page.getByRole('heading', { name: 'Reading Stats' })).toBeVisible()
    const statsStrip = page.getByTestId('creator-showcase-strip')
    await expect(statsStrip).toBeVisible()
    await expect(statsStrip.getByRole('link', { name: 'Grant Morrison' })).toBeVisible()
    await assertNoHorizontalOverflow(page)
    await assertOnlyControlsFocusable(page)
    await expect.poll(() => showcaseRequests.length).toBe(1)

    // Mobile widths
    await page.setViewportSize({ width: 390, height: 844 })
    const beforeMore = showcaseRequests.length
    await page.goto('/more')
    await expect(page.getByTestId('ambient-cover-canvas')).toBeVisible()
    await expect(page.getByTestId('creator-showcase-strip')).toHaveCount(0)
    await assertNoHorizontalOverflow(page)
    expect(showcaseRequests).toHaveLength(beforeMore)

    await page.goto('/reader-stats')
    await expect(page.getByTestId('creator-showcase-strip')).toBeVisible()
    await assertNoHorizontalOverflow(page)
    await assertOnlyControlsFocusable(page)
    await assertCompactLayout(page)

    await expect.poll(() => showcaseRequests.length).toBe(2)
    // No polling / no ComicVine API requests.
    const requestsAfterVisits = showcaseRequests.length
    await page.waitForTimeout(1500)
    expect(showcaseRequests.length).toBe(requestsAfterVisits)
    expect(comicVineRequests).toEqual([])
  })
})

/**
 * Issue #6515: the shared showcase wall in the idle desktop Roll workspace.
 *
 * A bounded synthetic Roll page supplies the same authenticated showcase
 * projection and eight distinct covers per creator. No owner data is read.
 */
function rollCoverUrl(issueId: number): string {
  return `https://cdn.example.test/covers/${issueId}.svg`
}

function makeRollShowcaseResponse(issueCount = 8) {
  const scene = (
    creatorKey: string,
    displayName: string,
    averageRating: number,
    ratingsCount: number,
    issueBase: number,
    seriesTitle: string,
    scoreFor: (index: number) => number,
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
      // observable in every one of them (#6515 acceptance).
      scene('creator:1', 'Grant Morrison', 8.4, 12, 101, 'Batman', (index) => 9 - index * 0.2),
      scene('creator:2', 'Jeff Lemire', 7.1, 20, 201, 'Animal Man', (index) => 7.5 - index * 0.1),
    ],
    fallback: { issues: [] },
  }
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

test.describe('Creator showcase wall on idle Roll (#6515)', () => {
  test('desktop idle Roll shows two 2×2 banks from one creator around a fixed die', async ({ page }, testInfo) => {
    const showcaseRequests = countShowcaseRequests(page)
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
    await expect(wall.getByRole('link', { name: 'Grant Morrison' })).toBeVisible()
    const issueList = wall.getByTestId('creator-showcase-issue-list')
    await expect(issueList).toContainText('Batman #1, rated 9.0')
    const tiles = wall.locator('[data-showcase-issue-id]')
    await expect(tiles).toHaveCount(8)

    const boxes = await tiles.evaluateAll((elements): TileBox[] =>
      elements.map((element) => {
        const rect = element.getBoundingClientRect()
        return {
          id: Number(element.getAttribute('data-showcase-issue-id')),
          x: rect.x,
          y: rect.y,
          width: rect.width,
          height: rect.height,
        }
      }),
    )
    const die = await page.locator('#main-die-3d').boundingBox()
    expect(die).not.toBeNull()
    const dieBox = { id: -1, x: die?.x ?? 0, y: die?.y ?? 0, width: die?.width ?? 0, height: die?.height ?? 0 }

    // Four distinct covers on each side, never repeated.
    const left = boxes.filter((box) => box.x + box.width <= dieBox.x + 1)
    const right = boxes.filter((box) => box.x >= dieBox.x + dieBox.width - 1)
    expect(left).toHaveLength(4)
    expect(right).toHaveLength(4)
    expect(new Set(boxes.map((box) => box.id)).size).toBe(8)
    expect(left.map((box) => box.id)).not.toEqual(right.map((box) => box.id))
    await expect.poll(() => new Set(coverRequests).size).toBe(8)

    // Each bank is exactly two columns by two rows.
    expect(new Set(left.map((box) => Math.round(box.x))).size).toBe(2)
    expect(new Set(left.map((box) => Math.round(box.y))).size).toBe(2)
    expect(new Set(right.map((box) => Math.round(box.x))).size).toBe(2)
    expect(new Set(right.map((box) => Math.round(box.y))).size).toBe(2)

    // The center stays clear: die, caption, candidate control and the
    // header's die-ladder navigation (#6515: clear die/caption/candidates/
    // navigation/controls).
    const caption = await page.locator('.roll-dice-caption').boundingBox()
    const candidates = await page.getByTestId('roll-candidates-trigger').boundingBox()
    const navigation = await page.locator('#die-selector').boundingBox()
    const reserved = [
      dieBox,
      { id: -2, x: caption?.x ?? 0, y: caption?.y ?? 0, width: caption?.width ?? 0, height: caption?.height ?? 0 },
      { id: -3, x: candidates?.x ?? 0, y: candidates?.y ?? 0, width: candidates?.width ?? 0, height: candidates?.height ?? 0 },
      { id: -4, x: navigation?.x ?? 0, y: navigation?.y ?? 0, width: navigation?.width ?? 0, height: navigation?.height ?? 0 },
    ]
    for (const box of boxes) {
      for (const other of reserved) expect(intersects(box, other)).toBe(false)
    }

    // No page widening and every tile stays inside the stage.
    const stage = await page.getByTestId('roll-stage').boundingBox()
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(1441)
    for (const box of boxes) {
      expect(box.x).toBeGreaterThanOrEqual((stage?.x ?? 0) - 1)
      expect(box.x + box.width).toBeLessThanOrEqual((stage?.x ?? 0) + (stage?.width ?? 0) + 1)
    }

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
    await expect(wall.getByRole('link', { name: 'Grant Morrison' })).toHaveCount(0)
    // The complete scene swaps together: creator link, personal average,
    // rated count and only the new creator's exact issue labels and scores.
    const sceneMeta = wall.getByTestId('creator-showcase-meta')
    await expect(sceneMeta).toContainText('Avg 7.1/5')
    await expect(sceneMeta).toContainText('20 rated')
    await expect(issueList).toContainText('Animal Man #1, rated 7.5')
    await expect(issueList).not.toContainText('Batman')
    const after = await Promise.all(controls.map((control) => control.boundingBox()))
    expect(after).toEqual(before)
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)

    // Previous returns the first complete scene with the die still fixed.
    await controls[0]!.click()
    await expect(wall.getByRole('link', { name: 'Grant Morrison' })).toBeVisible()
    await expect(sceneMeta).toContainText('Avg 8.4/5')
    await expect(sceneMeta).toContainText('12 rated')
    await expect(issueList).toContainText('Batman #1, rated 9.0')
    await expect(issueList).not.toContainText('Animal Man')
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)

    // One bounded showcase read and one request per distinct cover, no polling.
    await page.waitForTimeout(1500)
    expect(showcaseRequests).toHaveLength(1)
    // The wall reads the bounded showcase projection; Roll no longer sends
    // the retired Bootstrap read at all (#6498).
    expect(bootstrapRequests).toHaveLength(0)
    // The swapped scene loaded its own eight covers; no URL repeated.
    expect(new Set(coverRequests).size).toBe(16)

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
    // Rendered-behavior assertion, not a class check: the wall must win the
    // unlayered md+ grid rule while a roll is in flight.
    const wallDisplay = () => wall.evaluate((element) => getComputedStyle(element).display)
    await expect.poll(wallDisplay).toBe('grid')

    // Rolling suspends the slideshow but keeps the wall painted around the
    // die: the stage must not blank out during a roll (#6936).
    await page.locator('#main-die-3d').click()
    await expect(page.locator('#main-die-3d')).toHaveAttribute('aria-busy', 'true')
    await expect.poll(wallDisplay).toBe('grid')
    await expect(wall).toBeVisible()

    // The rating workspace keeps the wall out of sight either way: unmounted
    // with the stage (the #6045 rating composition) or display:none.
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    await expect(wall).toBeHidden()
  })

  test('phone Roll mounts no wall and requests no showcase art', async ({ page }) => {
    const showcaseRequests = countShowcaseRequests(page)
    const coverRequests = await installCoverRoutes(page)
    await openRollPage(page, { width: 390, height: 844 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
    })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    // No showcase surface at all: no wall, strip or mosaic (#6515).
    await expect(page.locator('[aria-label="Creator showcase"]')).toHaveCount(0)
    await page.waitForTimeout(1000)
    expect(showcaseRequests).toEqual([])
    expect(coverRequests).toEqual([])
  })

  test('desktop without spare space mounts no wall and requests no showcase art', async ({ page }) => {
    const showcaseRequests = countShowcaseRequests(page)
    const coverRequests = await installCoverRoutes(page)
    await openRollPage(page, { width: 800, height: 600 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
    })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    // No showcase surface at all: no wall, strip or mosaic (#6515).
    await expect(page.locator('[aria-label="Creator showcase"]')).toHaveCount(0)
    await page.waitForTimeout(1000)
    expect(showcaseRequests).toEqual([])
    expect(coverRequests).toEqual([])
  })

  test('fewer valid covers are omitted without repeating art or changing creator', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(5),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(wall.locator('[data-showcase-issue-id]')).toHaveCount(5)
    const ids = await wall.locator('[data-showcase-issue-id]').evaluateAll((elements) =>
      elements.map((element) => Number(element.getAttribute('data-showcase-issue-id'))),
    )
    expect(new Set(ids).size).toBe(5)
    expect(ids).toEqual([101, 102, 103, 104, 105])
    await expect(wall.getByRole('link', { name: 'Grant Morrison' })).toBeVisible()
  })

  test('a failed cover is omitted without repeating art or borrowing a creator', async ({
    page,
    allowExpectedBrowserFailures,
  }) => {
    // The broken cover's 404 is the behavior under test, not page noise.
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'covers/103.svg' })
    await installCoverRoutes(page, 103)
    await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, {
      showcase: makeRollShowcaseResponse(),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    const tiles = wall.locator('[data-showcase-issue-id]')
    // The broken tile disappears; the remaining seven stay distinct and in
    // rank order, with no repeated art and no other creator's covers.
    await expect(tiles).toHaveCount(7)
    const ids = await tiles.evaluateAll((elements) =>
      elements.map((element) => Number(element.getAttribute('data-showcase-issue-id'))),
    )
    expect(ids).toEqual([101, 102, 104, 105, 106, 107, 108])
    await expect(wall.getByRole('link', { name: 'Grant Morrison' })).toBeVisible()
    await expect(wall.getByTestId('creator-showcase-issue-list')).not.toContainText('Animal Man')
  })
})
