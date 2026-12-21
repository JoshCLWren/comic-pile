import { setTimeout as delayResponse } from 'node:timers/promises'
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const VIEWPORTS = [
  { width: 390, height: 844 },
  { width: 1440, height: 900 },
]

for (const viewport of VIEWPORTS) {
  test(`#7535 shows one Ready pool count before a delayed offer at ${viewport.width}px`, async ({ page }) => {
    await openRollPage(page, viewport, { value: 6 }, { eligibleCount: 3 })
    const status = page.getByTestId('roll-status-line')
    const count = page.getByText('3 comics in the pool', { exact: true })
    await expect(count).toHaveCount(1)
    await expect(status.getByText('3 comics in the pool', { exact: true })).toBeVisible()

    const details = status.getByText('Pool details', { exact: true })
    const faces = status.getByText('3 of 6 faces in play', { exact: true })
    await expect(faces).toBeHidden()
    await details.click()
    await expect(faces).toBeVisible()
    await details.click()
    await expect(faces).toBeHidden()

    const candidates = page.getByTestId('roll-candidates-trigger')
    await expect(candidates).toHaveAccessibleName('Candidates (3)')
    await expect(candidates.locator('.sr-only')).toHaveText('(3)')

    let delayedOffers = 0
    await page.route('**/api/v2/roll/offer', async (route) => {
      if (route.request().method() === 'POST') {
        delayedOffers += 1
        // Simulate service latency on this mocked response only.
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
