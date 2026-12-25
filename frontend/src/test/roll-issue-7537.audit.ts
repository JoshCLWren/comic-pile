import { gateRollOffers } from './gatedRollOffers'
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { makeRollShowcaseResponse, installCoverRoutes } from './rollShowcaseFixtures'

test.describe('Ready stage creator attribution (#7537)', () => {
  for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
    test(`shows the creator credit line during a delayed roll at ${viewport.width}px`, async ({ page }) => {
      await installCoverRoutes(page)
      const [offer] = await gateRollOffers(page)
      await openRollPage(page, viewport, { value: 20 }, { showcase: makeRollShowcaseResponse() })
      const wall = page.getByTestId('creator-showcase-wall')
      const artwork = wall.getByTestId('ambient-cover-canvas')
      const meta = wall.getByTestId('creator-showcase-meta')
      const credit = meta.getByTestId('creator-showcase-credit')
      await expect(artwork).toBeVisible()
      await expect(credit).toBeVisible()
      await expect(credit).toContainText('Mike Chiarello · Writer / Artist')
      const creditState = await credit.evaluate((element) => ({
        fontSize: Number.parseFloat(getComputedStyle(element).fontSize),
        clippedWidth: element.scrollWidth - element.clientWidth,
      }))
      expect(creditState.fontSize).toBeGreaterThanOrEqual(13)
      expect(creditState.clippedWidth).toBeLessThanOrEqual(1)
      await expect(meta.getByText(/Avg 9\.2\/5/)).toHaveClass(/\bsr-only\b/)
      await expect(meta.getByText(/14 rated comics/)).toHaveClass(/\bsr-only\b/)
      await expect(meta.getByText('Your ratings of these comics')).toHaveClass(/\bsr-only\b/)
      await expect(credit.locator('a, button, [tabindex="0"]')).toHaveCount(0)
      await expect(artwork.getByTestId('ambient-cover-tile').first()).toBeVisible()
      await page.locator('#main-die-3d').click()
      await offer.requested
      await expect(page.locator('#main-die-3d')).toHaveAttribute('aria-busy', 'true')
      await expect(artwork).toBeVisible()
      await expect(credit).toBeVisible()
      await expect(page.getByTestId('read-offer')).not.toBeVisible()
      offer.release()
      await expect(page.getByTestId('read-offer')).toBeVisible({ timeout: 15000 })
    })
  }
})
