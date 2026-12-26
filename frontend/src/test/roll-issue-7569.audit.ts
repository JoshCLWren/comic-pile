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

    // The test releases the offer itself and asserts the pending state first,
    // so the page is observed under the pending-offer condition without a
    // real sleep.
    const offerGates = await gateRollOffers(page)
    const [offerGate] = offerGates
    const response = page.waitForResponse((res) =>
      res.url().endsWith('/api/v2/roll/offer') && res.request().method() === 'POST',
    )
    await page.locator('#main-die-3d').click()
    await offerGate.requested
    // While the offer is held the roll is still pending: the pool caption is
    // gone and the offered comic has not opened yet.
    await expect(
      page.getByTestId('roll-dice-caption').locator('.roll-dice-caption-meta'),
    ).toBeHidden()
    offerGate.release()
    expect((await response).ok()).toBe(true)
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
    // Exactly one offer was posted for this roll.
    expect(offerGates.posts()).toBe(1)
  })
}
