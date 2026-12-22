/**
 * Issue #7799: one shared comic-cover wall behind every signed-in page.
 *
 * The audit walks the main authenticated routes at both recorded viewports and
 * proves, on the real screen, that the shell-owned wall is painted at the
 * lowest layer, stays pointer-inert, and keeps page controls clickable. A
 * client-side walk then proves navigation reuses the same wall node and the
 * same cached cover list instead of remounting or requesting covers per page.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'

declare global {
  interface Window {
    __coverWall?: Element | null
  }
}

const COVER_POOL = Array.from({ length: 24 }, (_, index) => ({
  issue_id: 900 + index,
  issue_number: String(index + 1),
  image_url: `https://covers.example.test/7799/${index + 1}.svg`,
}))

const ROUTES = [
  '/',
  '/queue',
  '/reading-lists',
  '/history',
  '/reader-stats',
  '/creators',
  '/search',
  '/more',
  '/settings',
  '/whats-new',
  '/glossary',
] as const

function coverSvg(index: number): string {
  const hue = (index * 41) % 360
  return `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="240" viewBox="0 0 160 240">` +
    `<rect width="160" height="240" fill="hsl(${hue} 55% 40%)"/>` +
    `<text x="16" y="120" font-size="40" fill="white">${index}</text></svg>`
}

async function expectWallPainted(page: Page): Promise<void> {
  const wall = page.getByTestId('app-cover-wall')
  await expect(wall).toBeVisible()
  await expect(wall).toHaveAttribute('aria-hidden', 'true')
  await expect(wall).toHaveCSS('position', 'fixed')
  await expect(wall).toHaveCSS('pointer-events', 'none')
  // Lowest layer: the shell owns a negative stacking index behind all content.
  expect(await wall.evaluate(element => Number(getComputedStyle(element).zIndex))).toBeLessThan(0)

  const canvas = wall.getByTestId('ambient-cover-canvas')
  await expect(canvas).toHaveAttribute('data-state', 'ready')
  await expect(canvas).toHaveAttribute('aria-hidden', 'true')
  await expect(canvas).toHaveCSS('pointer-events', 'none')
  await expect(canvas.getByTestId('ambient-cover-tile').first()).toBeVisible()
  // Painted, not merely mounted: at least one tile image decoded real pixels.
  await expect.poll(() => canvas.locator('img').evaluateAll(images =>
    images.filter(image => image instanceof HTMLImageElement && image.complete && image.naturalWidth > 0).length,
  )).toBeGreaterThan(0)
  // The scrim keeps foreground text readable over the art.
  expect(await canvas.getByTestId('ambient-cover-scrim').evaluate(element => {
    const color = getComputedStyle(element).backgroundColor
    return color !== 'rgba(0, 0, 0, 0)' && color !== 'transparent'
  })).toBe(true)

  const bounds = await wall.boundingBox()
  const viewport = page.viewportSize()
  if (!bounds || !viewport) throw new Error('Missing cover-wall or viewport bounds')
  expect(bounds.x).toBe(0)
  expect(bounds.y).toBe(0)
  expect(bounds.width).toBe(viewport.width)
  expect(bounds.height).toBe(viewport.height)
  // The wall is shell chrome, never inside the page's main content.
  expect(await wall.evaluate(element => element.closest('main'))).toBeNull()
}

test('the shared cover wall follows every signed-in route without blocking it', async ({
  authenticatedPage: page,
}) => {
  const ambientRequests: string[] = []
  page.on('request', request => {
    if (new URL(request.url()).pathname === '/api/v2/ambientCovers') ambientRequests.push(request.url())
  })
  await page.route('**/api/v2/ambientCovers**', route => route.fulfill({
    json: { items: COVER_POOL, next_page_token: null },
  }))
  await page.route('https://covers.example.test/7799/**', route => {
    const index = Number(new URL(route.request().url()).pathname.split('/').pop()?.split('.')[0] ?? '1')
    return route.fulfill({ contentType: 'image/svg+xml', body: coverSvg(index) })
  })

  // Start from a fresh document so the fixtures above answer the wall's first read.
  await page.reload()
  await expectWallPainted(page)

  for (const path of ROUTES) {
    const before = ambientRequests.length
    await page.goto(path)
    await expect(page).toHaveURL(new RegExp(`${path === '/' ? '/$' : `${path}$`}`))
    await expectWallPainted(page)
    // One document load asks for the shared cover list exactly once.
    expect(ambientRequests.length - before, `ambient reads on ${path}`).toBe(1)
    if (path === '/more') {
      const pause = page.getByRole('main').getByRole('button', { name: 'Pause background art' })
      await pause.click()
      await expect(pause).toHaveAttribute('aria-pressed', 'true')
      await expect(page.getByTestId('app-cover-wall')).toBeVisible()
      await pause.click()
      await expect(pause).toHaveAttribute('aria-pressed', 'false')
    }
  }

  // Client-side navigation must reuse the same wall node and cover cache.
  await page.goto('/queue')
  await expectWallPainted(page)
  await page.evaluate(() => {
    window.__coverWall = document.querySelector('[data-testid="app-cover-wall"]')
  })
  const requestsBeforeWalk = ambientRequests.length
  await page.locator('a[href="/history"]:visible').first().click()
  await expect(page).toHaveURL(/\/history$/)
  await expectWallPainted(page)
  await page.locator('a[href="/reader-stats"]:visible').first().click()
  await expect(page).toHaveURL(/\/reader-stats$/)
  await expectWallPainted(page)
  expect(await page.evaluate(() =>
    window.__coverWall === document.querySelector('[data-testid="app-cover-wall"]'),
  )).toBe(true)
  expect(ambientRequests.length).toBe(requestsBeforeWalk)
})
