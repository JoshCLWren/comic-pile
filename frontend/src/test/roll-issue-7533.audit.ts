import { expect } from '@playwright/test'
import { test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { openRollPage } from './rollStageFixtures'

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`#7533 distinguishes a pool preview from the reader's pick at ${viewport.width}px`, async ({ page }) => {
    await openRollPage(page, viewport, { value: 6 }, { eligibleCount: 3 })
    const caption = page.getByTestId('roll-dice-caption')
    const hint = caption.getByText('Tap the die to roll', { exact: true })
    const preview = caption.locator('.roll-dice-caption-meta')
    const title = caption.locator('.roll-dice-caption-title')
    await expect(preview).toContainText('In this roll')
    await expect(preview).toBeInViewport()
    await expect(title).toBeVisible()
    await expect(hint).toBeVisible()
    const previewSize = await title.evaluate(el => parseFloat(getComputedStyle(el).fontSize))
    expect(previewSize).toBeLessThan(await hint.evaluate(el => parseFloat(getComputedStyle(el).fontSize)))
    await expect(page.getByTestId('comic-header-title')).toBeHidden()

    const offerGates = await gateRollOffers(page)
    const [offerGate] = offerGates
    const request = page.waitForRequest(req => req.method() === 'POST' && req.url().endsWith('/api/v2/roll/offer'))
    await page.getByTestId('main-die-3d').click()
    await request
    // The offer is still held: the preview already says the roll is pending.
    await expect(preview).toBeHidden()
    offerGate.release()
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
    await expect(page.getByText('In this roll', { exact: true })).toBeHidden()
    // Exactly one offer opened the comic; a second POST would fail the gate.
    expect(offerGates.posts()).toBe(1)
  })
}
