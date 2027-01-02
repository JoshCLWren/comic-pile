/**
 * Issue #6724: primary comic artwork outranks ambient cover galleries.
 *
 * The ambient reader mosaic is decoration: every one of its covers must stay
 * genuinely lazy and low priority, only the current grid may be requested,
 * and rotation must remain bounded. Primary Rate artwork keeps its eager,
 * browser-default priority and is never serialized behind decorative art.
 *
 * Artwork is deterministic local SVG served through intercepted routes, so the
 * spec never depends on the external provider and can delay decorative
 * responses on purpose.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures } from './rollTransitionFixtures'

const POOL = '**/api/v2/ambientCovers**'
const AMBIENT_ART = '**/__ambient-art/**'

function coverSvg(label: string): string {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#445566"/><text x="20" y="160" fill="white" font-size="20">${label}</text></svg>`
}

async function installPool(page: Page) {
  const limits: number[] = []
  await page.route(POOL, route => {
    const query = new URL(route.request().url()).searchParams
    const limit = Number(query.get('limit'))
    const offset = Number(query.get('page_token') ?? 0)
    limits.push(limit)
    return route.fulfill({ json: {
      items: Array.from({ length: limit }, (_, i) => ({
        issue_id: i + offset + 1, issue_number: '1', image_url: `/__ambient-art/${i + offset + 1}.svg`,
      })),
      next_page_token: String(offset + limit),
    } })
  })
  return limits
}

/** Ambient cover URLs observed by the browser, in request order. */
function trackAmbientRequests(page: Page): string[] {
  const urls: string[] = []
  page.on('request', (request) => {
    if (request.url().includes('/__ambient-art/')) urls.push(request.url())
  })
  return urls
}

test.describe('ambient priority (#6724)', () => {
  for (const width of [1280, 390]) {
    test(`More tiles stay behind the menu and lazy/low at ${width}px (#6872)`, async ({ page }) => {
      await installFixtures(page, { die: 6, winner: 4 })
      await page.setViewportSize({ width, height: 844 })
      const requested = trackAmbientRequests(page)
      const limits = await installPool(page)
      const showcase: string[] = []
      page.on('request', request => {
        if (request.url().includes('/creators/showcase')) showcase.push(request.url())
      })
      await page.route(AMBIENT_ART, route =>
        route.fulfill({ contentType: 'image/svg+xml', body: coverSvg('ambient') }),
      )
      await page.goto('/more')
      const main = page.getByRole('main')
      // The wall is owned by the shared shell, not by this page (#7799).
      const wall = page.getByTestId('ambient-cover-canvas')
      await expect(wall).toHaveAttribute('data-state', 'ready')
      await expect(wall).toHaveAttribute('aria-hidden', 'true')
      await expect(wall).toHaveCSS('pointer-events', 'none')
      await expect(wall).toHaveCSS('position', 'absolute')
      await expect(main.getByTestId('creator-showcase-strip')).toHaveCount(0)
      const tiles = wall.locator('img')
      await expect.poll(() => tiles.evaluateAll(nodes =>
        new Set(nodes.filter(n => n instanceof HTMLImageElement && n.naturalWidth > 0)
          .map(n => n.getAttribute('src'))).size,
      )).toBe(await wall.getByTestId('ambient-cover-tile').count())
      const count = await tiles.count()
      expect(count).toBeGreaterThan(12)
      expect(count).toBeLessThanOrEqual(64)
      // The first page asks for the whole wall, up to the server cap (#8126).
      expect(limits.every(limit => limit > 0 && limit <= 64)).toBe(true)
      expect(limits.reduce((sum, n) => sum + n, 0)).toBe(count)
      expect(new Set(requested).size).toBe(count)
      await expect(wall.locator('img[loading="lazy"][fetchpriority="low"]')).toHaveCount(count)
      expect(await main.evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1)
      const bounds = await wall.boundingBox()
      const viewport = page.viewportSize()
      if (!bounds || !viewport) throw new Error('Missing wall or viewport bounds')
      expect(bounds.x).toBe(0)
      expect(bounds.y).toBe(0)
      expect(bounds.width).toBe(viewport.width)
      expect(bounds.height).toBe(viewport.height)
      expect(await wall.evaluate(el => el.closest('main'))).toBeNull()
      const links = main.getByRole('link')
      const first = links.first()
      const last = links.last()
      await expect(first).toHaveAttribute('href', '/creators')
      // The signed-in demo shortcut was removed (#7555).
      await expect(last).toHaveAttribute('href', '/glossary')
      const pause = main.getByRole('button', { name: 'Pause background art' })
      await pause.focus()
      await page.keyboard.press('Space')
      await expect(pause).toHaveAttribute('aria-pressed', 'true')
      for (const link of await links.all()) {
        await page.keyboard.press('Tab')
        await expect(link).toBeFocused()
        await link.click({ trial: true })
      }
      expect(showcase).toEqual([])
      await last.click()
      await expect(page).toHaveURL(/\/glossary$/)
    })
  }

  test('reduced motion keeps the ambient scene still past the 13s rotation', async ({
    page,
  }) => {
    await page.clock.install()
    await page.emulateMedia({ reducedMotion: 'reduce' })
    const requested = trackAmbientRequests(page)
    await installFixtures(page, { die: 6, winner: 4 })
    const limits = await installPool(page)
    await page.route(AMBIENT_ART, (route) =>
      route.fulfill({ status: 200, contentType: 'image/svg+xml', body: coverSvg('ambient') }),
    )

    await page.goto('/more')
    await expect(page.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
    await expect.poll(() => requested.length).toBeGreaterThan(0)

    await expect.poll(() => new Set(requested).size).toBe(await page.getByTestId('ambient-cover-tile').count())
    const pages = limits.length
    const urls = [...requested]
    await page.clock.fastForward(26_000)
    expect(limits).toHaveLength(pages)
    expect(requested).toEqual(urls)
  })

  test('primary Rate artwork starts promptly while decorative art is pending', async ({ page }) => {
    await installFixtures(page, { die: 6, winner: 4, providerCovers: true })

    // A second authenticated tab keeps ambient cover responses in flight so
    // the primary surface is exercised under real decorative contention.
    const ambientPage = await page.context().newPage()
    let releaseAmbient!: () => void
    const ambientGate = new Promise<void>((resolve) => {
      releaseAmbient = resolve
    })
    let ambientRequests = 0
    try {
      await ambientPage.addInitScript(() => {
        // about:blank has no storage; only real origins may install the token.
        if (window.location.protocol !== 'http:' && window.location.protocol !== 'https:') return
        localStorage.setItem('auth_token', 'test-access-token')
      })
      await installPool(ambientPage)
      await ambientPage.route(AMBIENT_ART, async (route) => {
        ambientRequests += 1
        await ambientGate
        await route.fulfill({ status: 200, contentType: 'image/svg+xml', body: coverSvg('ambient') })
      })
      await ambientPage.goto('/more')
      await expect(ambientPage.getByTestId('ambient-cover-canvas')).toHaveAttribute('data-state', 'ready')
      await expect.poll(() => ambientRequests).toBeGreaterThan(0)

      const originalRequests: string[] = []
      page.on('request', (request) => {
        if (request.url().includes('/a/uploads/original/') && request.url().includes('roll-4')) {
          originalRequests.push(request.url())
        }
      })

      await page.setViewportSize({ width: 1440, height: 900 })
      await page.goto('/', { waitUntil: 'domcontentloaded' })
      await expect(page.getByTestId('main-die-3d')).toBeVisible()
      await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
      await page.getByTestId('main-die-3d').click()

      await expect(page.locator('.roll-rate-stage')).toBeVisible({ timeout: 15000 })
      const primary = page.locator('.roll-rate-art-image img')
      await expect(primary).toHaveAttribute('loading', 'eager')
      // Winning Rate art is primary: it must not inherit the ambient low hint.
      expect(await primary.getAttribute('fetchpriority')).toBeNull()

      // Ambient art is still pending in the other tab: the large rendition must
      // still paint, and Rate never asks for the provider original (#8407).
      await expect(primary).toHaveAttribute('src', /\/scale_large\//)
      await expect.poll(
        () => primary.evaluate((element) => {
          // SAFETY: the locator targets the rendered Rate <img>.
          return (element as HTMLImageElement).naturalWidth
        }),
        { timeout: 5000 },
      ).toBeGreaterThan(0)
      expect(originalRequests).toEqual([])
    } finally {
      releaseAmbient()
      await ambientPage.close()
    }
  })
})
