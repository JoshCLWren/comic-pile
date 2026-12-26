/**
 * Issue #8014: Roll painted two comic walls at once, the dark shared one across
 * the screen and a brighter creator one in a rectangle behind the die. The
 * shell owns the only wall; an active creator replaces its artwork.
 *
 * The generic and creator covers are disjoint, so every painted tile names the
 * source it came from.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { hardToRead, measureTextContrast } from './pixelContrast'
import { FIXTURE_COVER_URL, openRollPage, type RollStageFixtureOptions } from './rollStageFixtures'

type Source = 'generic' | 'first' | 'second'

const coverUrl = (source: Source, index: number) => `https://covers.example.test/8014/${source}/${index}.svg`

const ambientPool = {
  items: Array.from({ length: 24 }, (_, index) => ({
    issue_id: 900 + index, issue_number: String(index + 1), image_url: coverUrl('generic', index),
  })),
  next_page_token: null,
}

function scene(source: 'first' | 'second', name: string, base: number) {
  return {
    canonical_creator_key: `creator:${source}`, display_name: name, average_rating: 4.5,
    ratings_count: 8, credited_roles: ['writer', 'artist'],
    coverage: { status: 'complete', rated_issue_count: 8, unrated_attributed_issue_count: 0 },
    issues: Array.from({ length: 8 }, (_, index) => ({
      issue_id: base + index, issue_number: String(index + 1), thread_id: base,
      thread_title: `${name} Comics`, effective_rating: 4.5, cover_url: coverUrl(source, index),
    })),
  }
}

const showcase = {
  scenes: [scene('first', 'First Creator', 100), scene('second', 'Second Creator', 200)],
  fallback: { issues: [] }, seed: 1, next_page_token: null,
}

/** Half the covers are near white and half near black, side by side. */
async function serveCovers(page: Page): Promise<void> {
  await page.route('https://covers.example.test/8014/**', route => {
    const [source, file] = new URL(route.request().url()).pathname.split('/').slice(-2)
    const index = Number.parseInt(file, 10)
    const hue = { generic: 210, first: 20, second: 130 }[source] ?? 0
    const [paper, ink] = index % 2 ? ['#fdfdfd', '#111'] : ['#0a0a0a', '#eee']
    return route.fulfill({
      contentType: 'image/svg+xml',
      body: `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="240"><rect width="160" height="240" fill="${paper}"/>` +
        `<rect y="70" width="160" height="90" fill="hsl(${hue} 85% 50%)"/>` +
        `<text x="10" y="50" font-size="34" font-weight="900" fill="${ink}">${source.toUpperCase()}</text>` +
        `<text x="50" y="220" font-size="60" font-weight="900" fill="${ink}">${index}</text></svg>`,
    })
  })
}

/** Every wall a reader can see right now, with the source of each painted tile. */
function paintedWalls(page: Page) {
  return page.evaluate(() => Array.from(document.querySelectorAll('.ambient-cover-canvas'))
    .filter(wall => wall.querySelector('.ambient-cover-canvas__tile')
      && wall.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true }))
    .map(wall => {
      const { x, y, width, height } = wall.getBoundingClientRect()
      const images = Array.from(wall.querySelectorAll('img'))
      return {
        shellOwned: wall.closest('[data-testid="app-cover-wall"]') !== null,
        bounds: { x, y, width, height },
        decoded: images.length > 0 && images.every(image => image.complete && image.naturalWidth > 0),
        sources: [...new Set(images.map(image => image.src.split('/').at(-2)))].sort(),
        wash: getComputedStyle(wall.querySelector('.ambient-cover-canvas__scrim') ?? wall).background,
      }
    }))
}

async function expectOneWall(page: Page, source: Source, state: string) {
  const viewport = page.viewportSize()
  await expect.poll(() => paintedWalls(page), { message: `${state}: one ${source} wall` }).toEqual([{
    shellOwned: true, bounds: { x: 0, y: 0, ...viewport }, decoded: true, sources: [source],
    wash: expect.any(String),
  }])
  const [wall] = await paintedWalls(page)
  return wall.wash
}

async function open(page: Page, options: RollStageFixtureOptions = {}): Promise<void> {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('An audit viewport is required')
  await serveCovers(page)
  await openRollPage(page, viewport, { value: 6 }, { coverUrl: FIXTURE_COVER_URL, ambientPool, showcase, ...options })
}

test('#8014 a creator replaces the one wall through idle, throw, result, rating and leaving Roll', async ({ page }, info) => {
  const shot = async (name: string) => info.attach(name, { body: await page.screenshot(), contentType: 'image/png' })
  const ambientReads: string[] = []
  page.on('request', request => {
    if (new URL(request.url()).pathname.endsWith('/ambientCovers')) ambientReads.push(request.url())
  })
  const [first, second] = await gateRollOffers(page, 2)
  await open(page, { offers: [
    { threadId: 1, issueId: 10, title: 'First Pick', issueNumber: '1', result: 1 },
    { threadId: 2, issueId: 20, title: 'Second Pick', issueNumber: '1', result: 2, snoozedCount: 1 },
  ] })

  const meta = page.getByTestId('creator-showcase-meta')
  await expect(meta).toContainText('First Creator')
  const creatorWash = await expectOneWall(page, 'first', 'idle')
  await shot('idle')
  await page.getByTestId('showcase-browse').click()
  await expect(meta).toContainText('Second Creator')
  await expectOneWall(page, 'second', 'after browsing')

  const die = page.getByTestId('main-die-3d')
  await die.click()
  await first.requested
  await expect(die).toHaveAttribute('aria-busy', 'true')
  await expectOneWall(page, 'second', 'throwing')
  await expect(meta).toBeVisible()
  await shot('throwing')
  first.release()
  await expect(die).toHaveClass(/dice-state-rolled/)
  await expectOneWall(page, 'second', 'result')

  await expect(page.getByTestId('comic-header-title')).toContainText('First Pick')
  await expect(meta).toBeHidden()
  await expectOneWall(page, 'second', 'rating')
  await shot('rating')

  await page.getByTestId('reroll-offer').click()
  await second.requested
  await expect(die).toBeVisible()
  await expectOneWall(page, 'second', 'rolling again')
  second.release()
  await expect(page.getByTestId('comic-header-title')).toContainText('Second Pick')
  await expectOneWall(page, 'second', 'second rating')

  await page.evaluate(() => {
    history.pushState({}, '', '/more')
    window.dispatchEvent(new PopStateEvent('popstate'))
  })
  await expect(page.getByRole('heading', { name: 'More', exact: true })).toBeVisible()
  expect(await expectOneWall(page, 'generic', 'left Roll'), 'both sources share one wash').toBe(creatorWash)
  await expect(meta).toHaveCount(0)
  expect(ambientReads, 'the shared pool is read once').toHaveLength(1)
})

for (const state of ['without a creator', 'while creators load', 'after creators fail'] as const) {
  test(`#8014 the shared wall is the only wall ${state}`, async ({ page, allowExpectedBrowserFailures }) => {
    let asked!: () => void
    const showcaseAsked = new Promise<void>(resolve => { asked = resolve })
    let release!: () => void
    const held = new Promise<void>(resolve => { release = resolve })
    if (state === 'after creators fail') {
      allowExpectedBrowserFailures.allow({ category: 'console', message: '/creators/showcase' })
    }
    await page.route('**/api/v2/creators/showcase**', async route => {
      asked()
      if (state === 'while creators load') await held
      if (state === 'after creators fail') return route.fulfill({ status: 500, json: { detail: 'unavailable' } })
      return route.fallback()
    })
    await open(page, state === 'without a creator' ? { showcase: { ...showcase, scenes: [] } } : {})
    await showcaseAsked
    await expectOneWall(page, 'generic', state)
    await expect(page.getByTestId('creator-showcase-meta')).toHaveCount(0)
    await expect(page.getByTestId('showcase-browse')).toHaveCount(0)
    if (state === 'while creators load') {
      release()
      await expect(page.getByTestId('creator-showcase-meta')).toContainText('First Creator')
      await expectOneWall(page, 'first', 'creators loaded')
    }
  })
}

for (const source of ['first', 'generic'] as const) {
  test(`#8014 the one ${source} wall leans with the die and stands up again`, async ({ page }) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    const [offer] = await gateRollOffers(page)
    await open(page, source === 'generic' ? { showcase: { ...showcase, scenes: [] } } : {})
    await expectOneWall(page, source, 'idle')
    const grid = page.locator('.ambient-cover-canvas__grid')
    const flat = await grid.evaluate(element => element.style.transform)
    expect(flat).toMatch(/^translateY/)
    await page.getByTestId('main-die-3d').click()
    await offer.requested
    await expect.poll(() => grid.evaluate(element => element.style.transform)).toContain('matrix3d')
    await expectOneWall(page, source, 'leaning')
    offer.release()
    await expect(page.getByTestId('comic-header-title')).toBeVisible()
    await expect.poll(() => grid.evaluate(element => element.style.transform)).toBe(flat)
    await expectOneWall(page, source, 'rating')
  })
}

test('#8014 Roll stays readable and usable over near-white and near-black covers', async ({ page }) => {
  await open(page)
  // Explicit viewport coverage for A12/A17: exercise both recorded audit widths.
  for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }] as const) {
    await page.setViewportSize(viewport)

    // Both palettes in both modes: the wash and the text backing are theme
    // colours, so a look the audit never paints could hide unreadable text.
    const looks = (['light', 'dark'] as const).flatMap(mode =>
      (['night-shift', 'newsprint'] as const).map(palette => ({ mode, palette })))
    for (const look of looks) {
      await page.emulateMedia({ colorScheme: look.mode })
      // Update the current document's storage once. Repeated init scripts
      // would all run on each reload in an unspecified order.
      await page.evaluate(
        value => localStorage.setItem('comic-pile-appearance:v1', value),
        JSON.stringify({ version: 1, ...look }),
      )
      await page.reload({ waitUntil: 'domcontentloaded' })
      await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', look.mode)
      await expect(page.locator('html')).toHaveAttribute('data-appearance-palette', look.palette)
      await expect(page.getByTestId('creator-showcase-meta')).toContainText('First Creator')
      await expectOneWall(page, 'first', `${look.palette} ${look.mode} ${viewport.width}px`)
      const lines = await measureTextContrast(page, 'main')
      expect(lines.map(line => line.text)).toEqual(expect.arrayContaining(['Comics in this roll', 'Browse creators']))
      expect(hardToRead(lines), `${look.palette} ${look.mode} ${viewport.width}px: text on the wall`).toEqual([])
    }

    const wall = page.getByTestId('app-cover-wall')
    await expect(wall).toHaveAttribute('aria-hidden', 'true')
    await expect(wall).toHaveCSS('pointer-events', 'none')
    await page.getByTestId('roll-candidates-trigger').click()
    await expect(page.getByTestId('roll-candidates-dialog')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('roll-candidates-dialog')).toBeHidden()
    await page.getByTestId('main-die-3d').focus()
    await expect(page.getByTestId('main-die-3d')).toBeFocused()

    // Reload without reseeding appearance. The final tested look and its
    // settled creator wall must return with the correct credit.
    await page.reload()
    await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', 'dark')
    await expect(page.locator('html')).toHaveAttribute('data-appearance-palette', 'newsprint')
    await expect(page.getByTestId('creator-showcase-meta')).toContainText('First Creator')
    await expectOneWall(page, 'first', `after reload ${viewport.width}px`)
  }

  await page.setViewportSize({ width: 320, height: 844 })
  // A stage this narrow has no room for the creator's credit, so the reader's own covers return.
  await expectOneWall(page, 'generic', '320px')
  await expect(page.getByTestId('creator-showcase-meta')).toHaveCount(0)
  expect(hardToRead(await measureTextContrast(page, 'main')), '320px: text on the wall').toEqual([])
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320)
})
