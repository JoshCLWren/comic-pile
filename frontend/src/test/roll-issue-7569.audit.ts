import { expect } from '@playwright/test'
import { test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { openRollPage } from './rollStageFixtures'

const VIEWPORTS = [
  { width: 390, height: 844 },
  { width: 1440, height: 900 },
]

for (const viewport of VIEWPORTS) {
  test(`#7569 audit model runs the roll page at ${viewport.width}px with a held offer`, async ({ page }) => {
    await openRollPage(page, viewport, { value: 6 }, { eligibleCount: 3 })

    // The test releases the offer itself, so the page is captured under the
    // pending-offer condition without a real sleep.
    const [offerGate] = await gateRollOffers(page)
    const response = page.waitForResponse((res) =>
      res.url().endsWith('/api/v2/roll/offer') && res.request().method() === 'POST',
    )
    await page.locator('#main-die-3d').click()
    await offerGate.requested
    offerGate.release()
    expect((await response).ok()).toBe(true)
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
  })
}
