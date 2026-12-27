/**
 * Issue #7225: Roll is a synchronized full-wall retrospective of one creator
 * at a time. Deterministic synthetic fixtures cover the Scot Eaton regression,
 * 6/15/64-cover scenes, full-population captions, delayed/skipped scenes and
 * network priority. No owner data or external services are used.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

function coverUrl(issueId: number): string {
  return `https://cdn.example.test/covers/${issueId}.svg`
}

interface SceneFixture {
  key: string
  name: string
  average: number
  ratingsCount: number
  roles: string[]
  base: number
  count: number
  title: string
}

function makeScene(scene: SceneFixture) {
  return {
    canonical_creator_key: scene.key,
    display_name: scene.name,
    average_rating: scene.average,
    ratings_count: scene.ratingsCount,
    credited_roles: scene.roles,
    coverage: { status: 'complete', rated_issue_count: scene.ratingsCount, unrated_attributed_issue_count: 0 },
    issues: Array.from({ length: scene.count }, (_, index) => ({
      issue_id: scene.base + index,
      issue_number: String(index + 1),
      thread_id: Math.floor(scene.base / 100),
      thread_title: scene.title,
      effective_rating: 4.5,
      cover_url: coverUrl(scene.base + index),
    })),
  }
}

function makeShowcase(scenes: SceneFixture[], fallbackIds: number[] = []) {
  return {
    scenes: scenes.map(makeScene),
    fallback: {
      issues: fallbackIds.map((id) => ({
        issue_id: id,
        issue_number: '1',
        thread_id: id,
        thread_title: `Unrelated ${id}`,
        effective_rating: 5,
        cover_url: coverUrl(id),
      })),
    },
    seed: 1,
    next_page_token: null,
  }
}

const SCENE_A: SceneFixture = {
  key: 'creator:a',
  name: 'Creator A',
  average: 4.5,
  ratingsCount: 6,
  roles: ['writer'],
  base: 100,
  count: 6,
  title: 'Alpha',
}
const SCENE_B: SceneFixture = {
  key: 'creator:b',
  name: 'Creator B',
  average: 4.2,
  ratingsCount: 15,
  roles: ['writer', 'artist'],
  base: 200,
  count: 15,
  title: 'Beta',
}
const SCENE_C: SceneFixture = {
  key: 'creator:c',
  name: 'Creator C',
  average: 4.8,
  ratingsCount: 64,
  roles: ['writer'],
  base: 300,
  count: 64,
  title: 'Gamma',
}

interface Tile {
  src: string
  x: number
  y: number
  width: number
  height: number
}

async function readCommitted(page: Page): Promise<{ tiles: Tile[]; columns: number }> {
  const canvas = page.locator(
    '[data-testid="app-cover-wall"] [data-testid="ambient-cover-canvas"]',
  )
  await expect(canvas).toHaveAttribute('data-state', 'ready')
  await expect(canvas).toHaveAttribute('data-art-ready', 'true')
  await expect(canvas.getByTestId('ambient-cover-tile').first()).toBeVisible()
  return page.evaluate(() => {
    const canvas = document.querySelector(
      '[data-testid="app-cover-wall"] [data-testid="ambient-cover-canvas"]',
    )
    const grid = canvas?.querySelector<HTMLElement>('.ambient-cover-canvas__grid')
    const columns = Number(grid?.style.gridTemplateColumns.match(/repeat\((\d+)/)?.[1] ?? 0)
    const tiles = Array.from(canvas?.querySelectorAll('[data-testid="ambient-cover-tile"]') ?? [])
    return {
      columns,
      tiles: tiles.map((tile) => {
        const rect = tile.getBoundingClientRect()
        const images = Array.from(tile.querySelectorAll('img'))
        return {
          src: images[images.length - 1]?.getAttribute('src') ?? '',
          x: rect.x,
          y: rect.y,
          width: rect.width,
          height: rect.height,
        }
      }),
    }
  })
}

function expectBalanced(tiles: Tile[], columns: number, distinct: number) {
  const counts = new Map<string, number>()
  for (const tile of tiles) counts.set(tile.src, (counts.get(tile.src) ?? 0) + 1)
  expect(counts.size).toBe(distinct)
  expect(Math.max(...counts.values()) - Math.min(...counts.values())).toBeLessThanOrEqual(1)
  tiles.forEach((tile, index) => {
    if (index % columns) expect(tile.src).not.toBe(tiles[index - 1].src)
    if (index >= columns) expect(tile.src).not.toBe(tiles[index - columns].src)
  })
}

async function installCoverRoutes(page: Page, options: { failIds?: number[]; holdIds?: number[]; gate?: Promise<void> } = {}) {
  const requests: string[] = []
  await page.route('**/covers/**', async (route) => {
    const url = route.request().url()
    requests.push(url)
    const id = Number(url.match(/covers\/(\d+)\.svg/)?.[1] ?? 0)
    if (options.holdIds?.includes(id) && options.gate) await options.gate
    if (options.failIds?.includes(id)) {
      await route.fulfill({ status: 404, body: '' })
      return
    }
    await route.fulfill({
      status: 200,
      contentType: 'image/svg+xml',
      body: `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#334455"/><text x="20" y="160" fill="white" font-size="24">${id}</text></svg>`,
    })
  })
  return requests
}

function trackRequests(page: Page) {
  const showcase: string[] = []
  const ambient: string[] = []
  const metadata: string[] = []
  page.on('request', (request) => {
    const url = request.url()
    if (url.includes('/v2/creators/showcase')) showcase.push(url)
    if (url.includes('/v2/ambientCovers')) ambient.push(url)
    if (url.includes('/v2/comicvine') || url.includes('metadata:refresh')) metadata.push(url)
  })
  return { showcase, ambient, metadata }
}

test.describe('Creator showcase wall (#7225)', () => {
  test('Scot Eaton is never shown and unrelated fallback art is never requested', async ({ page }) => {
    const requests = trackRequests(page)
    const covers = await installCoverRoutes(page)
    const scot = {
      canonical_creator_key: 'creator:scot',
      display_name: 'Scot Eaton',
      average_rating: 4,
      ratings_count: 1,
      credited_roles: ['penciler', 'artist'],
      coverage: { status: 'complete', rated_issue_count: 1, unrated_attributed_issue_count: 1 },
      issues: [
        {
          issue_id: 900,
          issue_number: '4',
          thread_id: 90,
          thread_title: "Showcase '96",
          effective_rating: 4,
          cover_url: coverUrl(900),
        },
        {
          issue_id: 901,
          issue_number: '70',
          thread_id: 90,
          thread_title: 'Doom Patrol',
          effective_rating: null,
          cover_url: coverUrl(901),
        },
      ],
    }
    const fallbackEntries: Array<[string, number]> = [
      ['X-Men', 950],
      ['BPRD', 951],
      ['Thanos', 952],
    ]
    const fallback = fallbackEntries.map(([title, id]) => ({
      issue_id: id,
      issue_number: '1',
      thread_id: id,
      thread_title: title,
      effective_rating: 5,
      cover_url: coverUrl(id),
    }))
    await openRollPage(page, { width: 1920, height: 927 }, { value: 20 }, {
      showcase: { scenes: [scot], fallback: { issues: fallback } },
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall).toBeVisible()
    await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'empty')
    await expect(wall.getByTestId('creator-showcase-meta')).toHaveCount(0)
    await expect(wall).not.toContainText('Scot Eaton')
    await expect(wall).not.toContainText('X-Men')
    await expect(wall).not.toContainText('BPRD')
    await expect(wall).not.toContainText('Thanos')
    await page.waitForTimeout(1000)
    // #7799 mounts one shared ambient wall on every signed-in page, so the
    // global wall makes its own cover-pool read; the creator showcase still
    // must not issue extra ambient pool requests.
    expect(requests.ambient).toHaveLength(1)
    expect(requests.metadata).toEqual([])
    expect(covers.filter((url) => /\/(900|901|950|951|952)\.svg$/.test(url))).toEqual([])
  })

  test('6, 15 and 64-cover scenes paint only the active creator with balanced repeats and full geometry', async ({ page }, testInfo) => {
    const requests = trackRequests(page)
    const covers = await installCoverRoutes(page)
    await openRollPage(page, { width: 1920, height: 927 }, { value: 20 }, {
      showcase: makeShowcase([SCENE_A, SCENE_B, SCENE_C], [950, 951, 952]),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall.getByRole('group', { name: 'Creator A' })).toBeAttached()
    const meta = wall.getByTestId('creator-showcase-meta')
    await expect(meta).toContainText('Creator A · Writer')
    await expect(meta).toContainText('Avg 4.5/5 · 6 rated comics')
    await expect(meta).toContainText('Your ratings of these comics')

    // The shell's wall fills the screen, not the stage (#8014).
    const wallBounds = await page.getByTestId('app-cover-wall').boundingBox()
    expect(wallBounds).toEqual({ x: 0, y: 0, ...page.viewportSize() })
    const wallBox = wallBounds!
    const a = await readCommitted(page)
    expect(a.tiles.length).toBeLessThanOrEqual(64)
    expect(a.tiles.every((tile) => /\/covers\/10[0-5]\.svg$/.test(tile.src))).toBe(true)
    expect(new Set(a.tiles.slice(0, 6).map((tile) => tile.src)).size).toBe(6)
    expectBalanced(a.tiles, a.columns, 6)
    for (const tile of a.tiles) {
      expect(Math.abs(tile.width / tile.height - 2 / 3)).toBeLessThan(0.02)
      expect(tile.x).toBeGreaterThanOrEqual(wallBox.x - 1.5)
      expect(tile.x + tile.width).toBeLessThanOrEqual(wallBox.x + wallBox.width + 1.5)
    }
    expect(Math.min(...a.tiles.map((tile) => tile.x))).toBeLessThanOrEqual(wallBox.x + 1.5)
    expect(Math.max(...a.tiles.map((tile) => tile.x + tile.width))).toBeGreaterThanOrEqual(wallBox.x + wallBox.width - 1.5)
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(1921)
    await expect(page.getByTestId('ambient-cover-canvas').locator('img').first()).toHaveAttribute('loading', 'lazy')
    await expect(page.getByTestId('ambient-cover-canvas').locator('img').first()).toHaveAttribute('fetchpriority', 'low')
    await testInfo.attach('issue-7225-6-cover-scene', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })

    const dieBefore = await page.locator('#main-die-3d').boundingBox()
    await wall.getByTestId('showcase-browse').click()
    await expect(wall.getByRole('group', { name: 'Creator B' })).toBeAttached()
    await expect(meta).toContainText('Creator B · Writer / Artist')
    await expect(meta).toContainText('Avg 4.2/5 · 15 rated comics')
    const b = await readCommitted(page)
    expect(b.tiles.every((tile) => /\/covers\/(20\d|21[0-4])\.svg$/.test(tile.src))).toBe(true)
    expect(new Set(b.tiles.slice(0, 15).map((tile) => tile.src)).size).toBe(15)
    expectBalanced(b.tiles, b.columns, 15)
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)
    await testInfo.attach('issue-7225-15-cover-scene', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })

    await wall.getByTestId('showcase-browse').click()
    await expect(wall.getByRole('group', { name: 'Creator C' })).toBeAttached()
    const c = await readCommitted(page)
    expect(c.tiles.length).toBeLessThanOrEqual(64)
    expect(c.tiles.every((tile) => /\/covers\/3\d\d\.svg$/.test(tile.src))).toBe(true)
    expect(new Set(c.tiles.map((tile) => tile.src)).size).toBe(c.tiles.length)

    await page.waitForTimeout(1500)
    expect(requests.showcase).toHaveLength(1)
    // #7799 mounts one shared ambient wall on every signed-in page, so the
    // global wall makes its own cover-pool read; the creator showcase still
    // must not issue extra ambient pool requests.
    expect(requests.ambient).toHaveLength(1)
    expect(requests.metadata).toEqual([])
    expect(covers.every((url) => /\/covers\/(10[0-5]|20\d|21[0-4]|3\d\d)\.svg$/.test(url))).toBe(true)
  })

  test('Alan Moore caption uses full-population stats and cover-only roles render correctly', async ({ page }) => {
    await installCoverRoutes(page)
    const alan = {
      ...SCENE_A,
      key: 'creator:alan',
      name: 'Alan Moore',
      average: 4.79,
      ratingsCount: 56,
      roles: ['writer', 'artist'],
      title: 'Swamp Thing',
    }
    const coverOnly = {
      ...SCENE_B,
      key: 'creator:cover',
      name: 'Cover Artist',
      average: 4,
      ratingsCount: 6,
      roles: ['cover'],
      title: 'Covers',
    }
    await openRollPage(page, { width: 1920, height: 927 }, { value: 20 }, {
      showcase: makeShowcase([alan, coverOnly]),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall.getByRole('group', { name: 'Alan Moore' })).toBeAttached()
    const meta = wall.getByTestId('creator-showcase-meta')
    await expect(meta).toContainText('Alan Moore · Writer / Artist')
    await expect(meta).toContainText('Avg 4.8/5 · 56 rated comics')
    await expect(meta).toContainText('Your ratings of these comics')
    await wall.getByTestId('showcase-browse').click()
    await expect(wall.getByRole('group', { name: 'Cover Artist' })).toBeAttached()
    await expect(meta).toContainText('Cover Artist · Cover artist')
  })

  test('a delayed next scene holds the prior wall and caption until its art is ready', async ({ page }) => {
    let release!: () => void
    const gate = new Promise<void>((resolve) => {
      release = resolve
    })
    await installCoverRoutes(page, { holdIds: [200, 201, 202, 203, 204, 205], gate })
    await openRollPage(page, { width: 1920, height: 927 }, { value: 20 }, {
      showcase: makeShowcase([SCENE_A, SCENE_B]),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall.getByRole('group', { name: 'Creator A' })).toBeAttached()
    await expect(page.getByTestId('ambient-cover-tile').first()).toBeVisible()
    const a = await readCommitted(page)
    await wall.getByTestId('showcase-browse').click()
    await expect(page.getByTestId('creator-exhibit-staging')).toHaveCount(1)
    await expect(wall.getByRole('group', { name: 'Creator A' })).toBeAttached()
    await expect(wall.getByRole('group', { name: 'Creator B' })).toHaveCount(0)
    expect((await readCommitted(page)).tiles).toEqual(a.tiles)
    release()
    await expect(wall.getByRole('group', { name: 'Creator B' })).toBeAttached()
    await expect(wall.getByRole('group', { name: 'Creator A' })).toHaveCount(0)
    expect((await readCommitted(page)).tiles.every((tile) => /\/covers\/(20\d|21[0-4])\.svg$/.test(tile.src))).toBe(true)
  })

  test('a next scene below six usable covers is skipped and never replaces the current creator', async ({
    page,
    allowExpectedBrowserFailures,
  }) => {
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'covers/200.svg' })
    allowExpectedBrowserFailures.allow({ category: 'console', message: 'covers/201.svg' })
    // Seven covers with two failures leaves five usable covers: below the
    // six-cover exhibition floor, so the whole scene must be skipped.
    const shortScene = { ...SCENE_B, ratingsCount: 7, count: 7 }
    const covers = await installCoverRoutes(page, { failIds: [200, 201] })
    await openRollPage(page, { width: 1920, height: 927 }, { value: 20 }, {
      showcase: makeShowcase([SCENE_A, shortScene]),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall.getByRole('group', { name: 'Creator A' })).toBeAttached()
    await expect(page.getByTestId('ambient-cover-tile').first()).toBeVisible()
    const a = await readCommitted(page)
    await wall.getByTestId('showcase-browse').click()
    // Wait for both failed covers to be requested, then for the skipped scene
    // to leave staging: the real signal that the six-cover floor rejected it.
    await expect
      .poll(() => {
        const ids = new Set(
          covers.map((url) => url.match(/\/covers\/(\d+)\.svg$/)?.[1]).filter(Boolean),
        )
        return ids.has('200') && ids.has('201')
      })
      .toBe(true)
    await expect(page.getByTestId('creator-exhibit-staging')).toHaveCount(0)
    await expect(wall.getByRole('group', { name: 'Creator A' })).toBeAttached()
    await expect(wall.getByRole('group', { name: 'Creator B' })).toHaveCount(0)
    expect((await readCommitted(page)).tiles).toEqual(a.tiles)
  })

  test('phone Roll keeps the creator wall, browse control and die geometry without overflow', async ({ page }) => {
    await installCoverRoutes(page)
    await openRollPage(page, { width: 390, height: 844 }, { value: 20 }, {
      showcase: makeShowcase([SCENE_A, SCENE_B]),
    })
    const wall = page.getByTestId('creator-showcase-wall')
    await expect(wall.getByRole('group', { name: 'Creator A' })).toBeAttached()
    const dieBefore = await page.locator('#main-die-3d').boundingBox()
    await wall.getByTestId('showcase-browse').click()
    await expect(wall.getByRole('group', { name: 'Creator B' })).toBeAttached()
    expect(await page.locator('#main-die-3d').boundingBox()).toEqual(dieBefore)
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(391)
    // #7536: prev/pause/next are off the Ready screen; only the single
    // labelled browse control remains.
    await expect(wall.getByTestId('showcase-browse')).toBeVisible()
    await expect(wall.getByTestId('showcase-prev')).toHaveCount(0)
    await expect(wall.getByTestId('showcase-toggle')).toHaveCount(0)
  })
})
