import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { makeRollShowcaseResponse, installCoverRoutes } from './rollShowcaseFixtures'

test.describe('Ready stage creator attribution (#7537)', () => {
  for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
    test(`shows the creator credit line during a delayed roll at ${viewport.width}px`, async ({ page }) => {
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
      const offer = page.waitForRequest((request) =>
        request.method() === 'POST' && new URL(request.url()).pathname === '/api/v2/roll/offer',
      )
      await page.evaluate(() => performance.mark('creator-wall-before-roll'))
      await page.locator('#main-die-3d').click()
      await offer
      await expect(page.locator('#main-die-3d')).toHaveAttribute('aria-busy', 'true')
      await expect(artwork).toBeVisible()
      await expect(credit).toBeVisible()
      await expect(page.getByTestId('read-offer')).toBeVisible({ timeout: 15000 })
      // A slow Playwright assertion is not proof that the offer was delayed.
      // Measure the actual in-page resource between request start and response end.
      const durations = await page.evaluate(() => {
        const mark = performance.getEntriesByName('creator-wall-before-roll')[0]
        return performance.getEntriesByType('resource')
          .filter((entry): entry is PerformanceResourceTiming =>
            entry instanceof PerformanceResourceTiming && entry.startTime >= mark.startTime
            && new URL(entry.name).pathname === '/api/v2/roll/offer',
          )
          .map(entry => entry.responseEnd - entry.startTime)
      })
      expect(durations).toHaveLength(1)
      expect(durations[0]).toBeGreaterThanOrEqual(1950)
    })
  }
})
