import { setTimeout as delayResponse } from 'node:timers/promises'
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`#7533 distinguishes a pool preview from the reader's pick at ${viewport.width}px`, async ({ page }) => {
    await openRollPage(page, viewport, { value: 6 }, { eligibleCount: 3 })
    const caption = page.getByTestId('roll-dice-caption')
    const hint = caption.getByText('Tap the die to roll', { exact: true })
    const preview = caption.locator('.roll-dice-caption-meta')
    const title = caption.locator('.roll-dice-caption-title')
    await expect(preview).toContainText('In the pool')
    await expect(preview).toBeInViewport()
    await expect(title).toBeVisible()
    await expect(hint).toBeVisible()
    const previewSize = await title.evaluate(el => parseFloat(getComputedStyle(el).fontSize))
    expect(previewSize).toBeLessThan(await hint.evaluate(el => parseFloat(getComputedStyle(el).fontSize)))
    await expect(page.getByTestId('comic-header-title')).toBeHidden()

    let offers = 0
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') {
        offers += 1
        await delayResponse(2000)
      }
      await route.fallback()
    })
    const request = page.waitForRequest(req => req.method() === 'POST' && req.url().endsWith('/api/v2/roll/offer'))
    await page.getByTestId('main-die-3d').click()
    await request
    await expect(preview).toBeHidden()
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
    await expect(page.getByText('In the pool', { exact: true })).toBeHidden()
    expect(offers).toBe(1)
  })
}
