/**
 * Issue #8015: text-heavy pages printed their words straight onto the comic
 * wall, and Roll's rating screen printed the credits onto its enlarged cover.
 * Every line is measured against the pixels painted behind it, over covers that
 * are near white, near black, and striped with both.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { hardToRead, measureTextContrast } from './pixelContrast'
import { installFixtures, openRollPage } from './rollStageFixtures'

const ambientPool = {
  items: Array.from({ length: 24 }, (_, index) => ({
    issue_id: 900 + index, issue_number: String(index + 1),
    image_url: `https://covers.example.test/8015/${['bright', 'dark', 'busy'][index % 3]}.svg`,
  })),
  next_page_token: null,
}

function coverSvg(kind: string): string {
  const stripes = Array.from({ length: 12 }, (_, index) => `<rect y="${index * 20}" width="160" height="10" fill="#fdfdfd"/>`).join('')
  return `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="240"><rect width="160" height="240" ` +
    `fill="${kind === 'bright' ? '#fdfdfd' : '#050505'}"/>${kind === 'busy' ? stripes : ''}</svg>`
}

async function serveCovers(page: Page): Promise<void> {
  await page.route('https://covers.example.test/8015/**', route => route.fulfill({
    contentType: 'image/svg+xml',
    body: coverSvg(route.request().url().split('/').at(-1)?.split('.')[0] ?? 'busy'),
  }))
}

const releases = Array.from({ length: 8 }, (_, index) => ({
  id: index + 1, category: ['New', 'Fixed', 'Improved'][index % 3], body: null, sort_order: index,
  title: `Reading lists keep their order when issue ${index + 1} is added`,
  summary: 'Adding a missing issue to the middle of a list used to push it to the end. It now lands where the story needs it.',
  released_at: `2026-12-${20 - Math.floor(index / 2)}T12:15:00Z`, created_at: '2026-12-20T12:15:00Z', updated_at: '2026-12-20T12:15:00Z',
}))

const coverage = {
  ratings_complete: false, read_unrated_complete: false, upcoming_complete: false,
  rated_issues_total: 900, rated_issues_with_creator_metadata: 700, read_unrated_issues_total: 9,
  read_unrated_issues_with_creator_metadata: 3, unread_issues_total: 90, unread_issues_with_creator_metadata: 40,
}

const creator = {
  canonical_creator_key: 'creator:7', display_name: 'Ana Reyes', normalized_roles: ['writer'],
  average_rating: 4.1, ratings_count: 222, read_unrated_count: 12, upcoming_count: 31,
}

async function serveContent(page: Page): Promise<void> {
  await serveCovers(page)
  await page.route('**/api/v2/releases**', route => route.fulfill({
    json: { releases, next_cursor: null, limit: 20, total: releases.length },
  }))
  await page.route('**/api/v2/creators/creator*', route => route.fulfill({ json: {
    summary: creator, coverage, role_stats: [], rated_issues: [], read_unrated_issues: [], upcoming_issues: [],
    next_cursor: null, rating_distribution: null, insights: null,
  } }))
}

/** Reads the page from top to bottom, one screen at a time. */
async function expectReadable(page: Page, state: string, selector = 'main'): Promise<void> {
  const screens = await page.evaluate(() => {
    window.scrollTo(0, 0)
    return Math.ceil(document.documentElement.scrollHeight / innerHeight)
  })
  let measured = 0
  for (let screen = 0; screen < screens; screen += 1) {
    await page.evaluate(at => window.scrollTo(0, at * innerHeight), screen)
    const lines = await measureTextContrast(page, selector)
    measured += lines.length
    expect(hardToRead(lines), `${state}, screen ${screen + 1}`).toEqual([])
  }
  expect(measured, `${state}: text was measured`).toBeGreaterThan(0)
  expect(await page.evaluate(() => document.documentElement.scrollWidth), `${state}: no sideways scroll`)
    .toBeLessThanOrEqual(page.viewportSize()?.width ?? 0)
}

const LOOKS = (['light', 'dark'] as const).flatMap(mode =>
  (['night-shift', 'newsprint'] as const).map(palette => ({ mode, palette })))

async function setLook(page: Page, look: typeof LOOKS[number]): Promise<void> {
  await page.addInitScript(value => localStorage.setItem('comic-pile-appearance:v1', value), JSON.stringify({ version: 1, ...look }))
}

const PAGES = [
  { path: '/whats-new', text: 'Reading lists keep their order when issue 1 is added' },
  { path: '/glossary', text: 'Glossary' },
  { path: '/settings', text: 'Appearance' },
  { path: '/creators/creator%3A7', text: 'Ana Reyes' },
  { path: '/reading-lists/not-a-list', text: 'Reading List not found.' },
  { path: '/reading-lists', text: 'Reading Lists' },
] as const

/** One reading surface behind the whole column, not a backing per line. */
async function expectOneReadingSurface(page: Page, state: string): Promise<void> {
  const surface = await page.getByRole('main').evaluate(main => {
    const painted = Array.from(main.querySelectorAll<HTMLElement>('.cover-wall-reading-surface'))
      .filter(element => element.getBoundingClientRect().height > 1)
    const first = painted[0]
    const pageColor = document.createElement('div')
    pageColor.style.color = 'var(--theme-bg-page)'
    document.body.append(pageColor)
    const page = getComputedStyle(pageColor).color
    pageColor.remove()
    const bounds = first?.getBoundingClientRect() ?? { left: 0, right: 0 }
    return {
      count: painted.length,
      // Chromium serialises the page colour and its mix as one painted colour.
      surface: first ? getComputedStyle(first).backgroundColor : '',
      page,
      bounds: { left: bounds.left, right: bounds.right },
    }
  })
  expect(surface.count, `${state}: one reading surface`).toBe(1)
  const channels = (surface.surface.match(/[\d.]+/g) ?? []).map(Number)
  const [surfaceRed, surfaceGreen, surfaceBlue] = channels
  const [pageRed, pageGreen, pageBlue] = (surface.page.match(/[\d.]+/g) ?? []).map(Number)
  // The covers may show faintly through a heavier page colour, never past a
  // see-through surface that lets the art's lettering compete with the words.
  expect(channels[3] ?? 1, `${state}: reading surface is not transparent`).toBeGreaterThanOrEqual(0.9)
  expect(
    Math.abs(surfaceRed - pageRed) + Math.abs(surfaceGreen - pageGreen) + Math.abs(surfaceBlue - pageBlue),
    `${state}: reading surface keeps the page colour`,
  ).toBeLessThan(40)
  const viewport = page.viewportSize()?.width ?? 0
  expect(surface.bounds.left, `${state}: surface starts inside the viewport`).toBeGreaterThanOrEqual(0)
  expect(surface.bounds.right, `${state}: surface ends inside the viewport`).toBeLessThanOrEqual(viewport)
}

for (const look of LOOKS) {
  test(`#8015 text-heavy pages read clearly in ${look.palette} ${look.mode}`, async ({ page }) => {
    await setLook(page, look)
    await installFixtures(page, { value: 6 }, { ambientPool })
    await serveContent(page)
    const { width, height } = page.viewportSize() ?? { width: 390, height: 844 }
    for (const { path, text } of PAGES) {
      await page.goto(path)
      await expect(page.locator('html')).toHaveAttribute('data-appearance-palette', look.palette)
      await expect(page.getByRole('main').getByText(text, { exact: true }).first()).toBeVisible()
      await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
      await expectReadable(page, `${path} at ${width}px`)
      await expectOneReadingSurface(page, `${path} at ${width}px`)
      if (path === '/whats-new' && width < 768) {
        await page.setViewportSize({ width: 320, height })
        await expectReadable(page, `${path} at 320px`)
        await page.setViewportSize({ width, height })
      }
    }
  })

  test(`#8015 the rating screen reads clearly over its big cover in ${look.palette} ${look.mode}`, async ({ page }) => {
    let cover = 'bright'
    const coverUrl = 'https://covers.example.test/8015/rolled.svg'
    await setLook(page, look)
    await serveContent(page)
    await page.route(coverUrl, route => route.fulfill({ contentType: 'image/svg+xml', body: coverSvg(cover) }))
    await page.route('**/api/v2/creators/summaries**', route => route.fulfill({
      json: { summaries: { 'creator:7': creator }, coverage },
    }))
    await page.route('**/comicvine', route => route.fulfill({ json: {
      name: 'The Long Night', image_url: coverUrl, cover_date: '1994-03-01', story_arcs: [],
      creators: [{ name: 'Ana Reyes', creator_id: 7, roles: ['writer'] }], characters: [], teams: [],
    } }))
    await openRollPage(page, page.viewportSize() ?? { width: 390, height: 844 }, { value: 6 }, { ambientPool, coverUrl })
    await page.getByTestId('main-die-3d').click()
    await page.getByTestId('read-offer').click()
    for (cover of ['bright', 'dark', 'busy']) {
      // A reload keeps the comic being read and paints it with the next cover.
      await page.reload()
      await expect(page.getByTestId('rating-region-comic').getByText('222+ rated')).toBeVisible()
      await expect.poll(() => page.locator('.roll-rate-art img').evaluateAll(images =>
        images.length > 0 && images.every(image => image instanceof HTMLImageElement && image.complete && image.naturalWidth > 0),
      )).toBe(true)
      await expectReadable(page, `rating over a ${cover} cover`, '[data-testid="rating-region-comic"]')
      await expectOneReadingSurface(page, `rating over a ${cover} cover`)
      await page.evaluate(() => window.scrollTo(0, 0))
      const back = await measureTextContrast(page, '[data-testid="roll-rate-back-to-queue"], [data-testid="roll-back-to-queue"]')
      expect(back.length, `${cover}: way back is on screen`).toBeGreaterThan(0)
      expect(hardToRead(back), `${cover}: way back`).toEqual([])
    }
  })
}
