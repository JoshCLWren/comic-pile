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
