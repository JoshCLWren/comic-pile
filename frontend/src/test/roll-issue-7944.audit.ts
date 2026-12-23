import { expect, test } from './fixtures'
import { installFixtures } from './rollStageFixtures'

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }, { width: 1760, height: 850 }]) {
  for (const failure of ['503', 'timeout'] as const) {
    test(`#7944 retains the root layout during a ${failure} and recovery at ${viewport.width}px`, async ({ page }) => {
      await page.setViewportSize(viewport)
      await installFixtures(page, { value: 20 }, { eligibleCount: 5 })
      await page.goto('/')
      const nav = page.getByLabel(viewport.width < 768 ? 'Mobile navigation' : 'Desktop navigation', { exact: true })
      const main = page.locator('[data-authenticated-shell] > main')
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await expect(nav).toBeVisible()
      const before = await main.boundingBox()
      expect(before).not.toBeNull()
      let failed = false
      let releaseRecovery!: () => void
      const recoveryGate = new Promise<void>(resolve => { releaseRecovery = resolve })
      await page.route('**/api/v2/auth/me', async route => {
        if (failed) {
          await recoveryGate
          return route.fallback()
        }
        failed = true
        return failure === '503'
          ? route.fulfill({ status: 503, json: { detail: 'database_unavailable' } })
          : route.abort('timedout')
      })
      await page.evaluate(() => window.dispatchEvent(new PageTransitionEvent('pageshow', { persisted: true })))
      const overlay = page.getByTestId('degraded-service-state')
      await expect(overlay).toBeVisible()
      await expect(nav).toBeVisible()
      expect((await main.boundingBox())?.x).toBe(before?.x)
      expect((await main.boundingBox())?.width).toBe(before?.width)
      await expect(page.locator('[data-public-shell]')).toHaveCount(0)
      await overlay.getByRole('button', { name: 'Try again' }).click()
      releaseRecovery()
      await expect(overlay).toBeHidden()
      await expect(nav).toBeVisible()
      expect((await main.boundingBox())?.x).toBe(before?.x)
      expect((await main.boundingBox())?.width).toBe(before?.width)
    })
  }
}
