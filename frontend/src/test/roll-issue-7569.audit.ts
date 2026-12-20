import { setTimeout as delayResponse } from 'node:timers/promises'
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const VIEWPORTS = [
  { width: 390, height: 844 },
  { width: 1440, height: 900 },
]

for (const viewport of VIEWPORTS) {
  test(`#7569 audit model runs the roll page at ${viewport.width}px with a delayed offer`, async ({ page }) => {
    await openRollPage(page, viewport, { value: 6 }, { eligibleCount: 3 })

    // The Rendered UI Audit injects 2s of latency on POST /api/v2/roll/offer so
    // the page is captured under the same delayed-offer condition the acceptance
    // model requires. The route falls through to the fixture response so the
    // roll still completes.
    let delayedOffers = 0
    await page.route('**/api/v2/roll/offer', async (route) => {
      if (route.request().method() === 'POST') {
        delayedOffers += 1
        await delayResponse(2000)
      }
      await route.fallback()
    })
    const response = page.waitForResponse((res) =>
      res.url().endsWith('/api/v2/roll/offer') && res.request().method() === 'POST',
    )
    await page.locator('#main-die-3d').click()
    expect((await response).ok()).toBe(true)
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
    expect(delayedOffers).toBe(1)
  })
}
