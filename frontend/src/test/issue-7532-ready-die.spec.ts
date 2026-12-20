import { setTimeout as delay } from 'node:timers/promises'
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

test.use({ video: 'on' })

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`the die owns the Ready action at ${viewport.width}px with a slow offer`, async ({ page }) => {
    await openRollPage(page, viewport, { value: 20 })
    let offers = 0
    await page.route('**/roll/offer', async route => {
      offers += 1
      await delay(2000)
      await route.fallback()
    })
    const die = page.getByRole('button', { name: 'Roll the d20', exact: true })
    const hint = page.getByText('Tap the die to roll', { exact: true })
    await expect(die).toHaveCount(1)
    await expect(hint).toBeVisible()
    expect(await hint.evaluate(el => parseFloat(getComputedStyle(el).fontSize))).toBeGreaterThanOrEqual(16)
    await die.focus()
    await die.press('Enter')
    await expect(hint).toBeHidden()
    await expect(die).toBeDisabled()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    expect(offers).toBe(1)
  })
}
