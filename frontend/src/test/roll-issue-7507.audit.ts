import { setTimeout as delay } from 'node:timers/promises'
import { expect, test } from './fixtures'
import { createThread, gotoRollPage, waitForRollPageReady } from './helpers'

const offerDelayMs = 2_000

// #7507: one cached, single-use pre-drawn next roll offer per reader per branch.
// With a 2s injected delay on POST /api/v2/roll/offer, the page must request
// exactly one offer and wait for it (no double-fetch or retry loop), at both
// mobile and desktop viewports.
for (const width of [390, 1440]) {
  test(`#7507: the pre-drawn roll offer is requested exactly once under delay at ${width}px`, async ({
    page,
  }) => {
    await page.setViewportSize({ width, height: width === 390 ? 844 : 900 })
    await createThread(page, { title: 'Pre-draw audit', total_issues: 3, issues_remaining: 3 })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    let offerRequests = 0
    const started = await page.evaluate(() => performance.now())
    await page.route('**/api/v2/roll/offer', async (route) => {
      if (route.request().method() === 'POST') {
        offerRequests += 1
        await delay(offerDelayMs)
      }
      await route.continue()
    })

    await page.getByTestId('main-die-3d').click()
    // Wait for the (delayed) offer response so the timing assertion is honest.
    await page.waitForResponse(
      (response) =>
        response.url().includes('/api/v2/roll/offer') && response.request().method() === 'POST',
    )
    // Single-use pre-draw: exactly one offer request even while it is delayed.
    expect(offerRequests).toBe(1)
    const elapsed = await page.evaluate((t) => performance.now() - t, started)
    expect(elapsed).toBeGreaterThanOrEqual(offerDelayMs)

    // The single pre-draw was consumed and produced a consumable result.
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.getByTestId('roll-rate-stage')).toBeVisible()
  })
}
