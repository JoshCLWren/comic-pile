import { setTimeout as delay } from 'node:timers/promises'
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

declare global {
  interface Window {
    __rollT0?: number
    __rollT1?: number
    __rollT2?: number
  }
}

const issues = Array.from({ length: 6 }, (_, index) => ({
  issue_id: index + 1,
  issue_number: String(index + 1),
  thread_id: 1,
  thread_title: 'Mosaic panel',
  effective_rating: 4,
  cover_url: `https://covers.example.test/art/${index}.svg`,
}))

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`cover wall recedes behind the tappable die at ${viewport.width}px`, async ({ page }) => {
    await page.route('https://covers.example.test/art/**', async (route) => {
      const panel = Number(new URL(route.request().url()).pathname.split('/').pop()?.split('.')[0])
      await route.fulfill({
        contentType: 'image/svg+xml',
        body: `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 96"><rect width="64" height="96" fill="hsl(${panel * 55} 60% 45%)"/><path d="M0 82L64 6M0 90L64 14" stroke="white" stroke-width="3"/><text x="5" y="28" fill="white">${panel + 1}</text></svg>`,
      })
    })
    await page.route('**/api/v2/roll/offer*', async (route) => {
      if (route.request().method() === 'POST') await delay(2000)
      await route.fallback()
    })
    await openRollPage(page, viewport, { value: 20 }, {
      coverUrl: FIXTURE_COVER_URL,
      showcase: {
        scenes: [{
          canonical_creator_key: 'creator:focus', display_name: 'Fixture artist',
          average_rating: 4, ratings_count: 6, credited_roles: ['artist'],
          coverage: { status: 'complete', rated_issue_count: 6, unrated_attributed_issue_count: 0 },
          issues,
        }],
        fallback: { issues: [] }, seed: 1, next_page_token: null,
      },
    })
    const canvas = page.getByTestId('ambient-cover-canvas')
    await expect(canvas).toHaveAttribute('data-art-ready', 'true')
    const scrim = canvas.getByTestId('ambient-cover-scrim')
    await expect(scrim).toHaveCSS('backdrop-filter', /blur\([1-9]/)
    await expect(scrim).toHaveCSS('mask-image', /radial-gradient/)
    await expect(scrim).toHaveCSS('pointer-events', 'none')
    const die = page.locator('#main-die-3d')
    await expect(die).toHaveCSS('backdrop-filter', 'none')
    await expect(die).toHaveCSS('mask-image', 'none')
    // Record the click moment inside the page so network completion is measured
    // separately from the UI paint that follows it.
    await page.evaluate(() => { window.__rollT0 = performance.now() })
    await die.click()
    // Network completion: the offer response carries the injected (~2s) latency,
    // so it is expected to be slow. Do not bound the UI by it.
    await page.waitForResponse((response) =>
      new URL(response.url()).pathname === '/api/v2/roll/offer' &&
      response.request().method() === 'POST' && response.ok(),
    )
    await page.evaluate(() => { window.__rollT1 = performance.now() })
    // UI interaction budget: once data arrives, the winner must paint promptly.
    // Measured inside the page, apart from network completion.
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1', { timeout: 15000 })
    await page.evaluate(() => { window.__rollT2 = performance.now() })
    const timings = await page.evaluate(() => ({
      networkMs: window.__rollT1! - window.__rollT0!,
      paintMs: window.__rollT2! - window.__rollT1!,
    }))
    // Injected latency is retained (~2s); the UI paint after the response stays
    // within the interaction budget, measured inside the page.
    expect(timings.networkMs).toBeGreaterThanOrEqual(1500)
    expect(timings.paintMs).toBeLessThanOrEqual(200)
  })
}
