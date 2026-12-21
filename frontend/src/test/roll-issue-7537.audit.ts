import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { makeRollShowcaseResponse, installCoverRoutes } from './rollShowcaseFixtures'

test.describe('Ready stage creator attribution (#7537)', () => {
  for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
    test(`keeps the artwork but no creator card during a delayed roll at ${viewport.width}px`, async ({ page }) => {
      await installCoverRoutes(page)
      await page.route('**/api/v2/roll/offer', async (route) => {
        // Simulate real offer latency, then use the existing deterministic fixture.
        if (route.request().method() === 'POST') {
          await new Promise<void>((resolve) => setTimeout(resolve, 2000))
        }
        await route.fallback()
      })
      await openRollPage(page, viewport, { value: 20 }, { showcase: makeRollShowcaseResponse() })
      const wall = page.getByTestId('creator-showcase-wall')
      const artwork = wall.getByTestId('ambient-cover-canvas')
      const credit = wall.getByRole('group', { name: 'Mike Chiarello' })
      await expect(artwork).toBeVisible()
      await expect(credit).toHaveCSS('width', '1px')
      await expect(credit).toHaveCSS('height', '1px')
      await expect(credit).toContainText('Mike Chiarello · Writer / Artist')
      await expect(credit).toContainText('14 rated comics')
      await expect(credit.locator('a, button, [tabindex="0"]')).toHaveCount(0)
      await expect(artwork.getByTestId('ambient-cover-tile').first()).toBeVisible()
      const offer = page.waitForRequest((request) =>
        request.method() === 'POST' && new URL(request.url()).pathname === '/api/v2/roll/offer',
      )
      await page.locator('#main-die-3d').click()
      await offer
      await expect(page.locator('#main-die-3d')).toHaveAttribute('aria-busy', 'true')
      await expect(artwork).toBeVisible()
      await expect(credit).toHaveCSS('width', '1px')
      await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    })
  }
})
