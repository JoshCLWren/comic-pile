import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, waitForRollPageReady } from './helpers'

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test.describe(`Reading order on the Roll result at ${viewport.width}px`, () => {
    test.use({ viewport, video: { mode: 'on', size: viewport } })

    test('one collapsed section reveals the issue’s reading order after a delayed offer', async ({ authenticatedPage: page }) => {
      await createThread(page, { title: 'Reading order sample', total_issues: 3, issues_remaining: 3 })
      await gotoRollPage(page)
      await waitForRollPageReady(page)
      let delayedOffers = 0
      await page.route('**/api/v2/roll/offer', async (route) => {
        if (route.request().method() === 'POST') {
          delayedOffers += 1
          // Deliberate acceptance condition: exercise a slow offer, not a fast local response.
          await new Promise((resolve) => setTimeout(resolve, 2_000))
        }
        await route.continue()
      })
      await page.getByTestId('main-die-3d').click()
      const section = page.getByRole('region', { name: 'Reading order', exact: true })
      const toggle = section.getByRole('button', { name: 'Reading order' })
      await expect(toggle).toHaveAttribute('aria-expanded', 'false')
      expect(delayedOffers).toBe(1)
      await toggle.click()
      for (const name of ['Why now?', 'Anything to read first?', 'What’s next?']) {
        await expect(section.getByRole('heading', { name })).toBeVisible()
      }
      await toggle.click()
      await expect(section.getByRole('heading', { name: 'Why now?' })).toHaveCount(0)
    })
  })
}
