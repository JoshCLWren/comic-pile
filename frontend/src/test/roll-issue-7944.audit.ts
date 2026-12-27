import { expect, test } from './fixtures'
import { installFixtures } from './rollStageFixtures'

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }, { width: 1760, height: 850 }]) {
  for (const failure of ['503', 'timeout'] as const) {
    test(`#7944 retains the root layout during a ${failure} and recovery at ${viewport.width}px`, async ({ page, allowExpectedBrowserFailures }) => {
      await page.setViewportSize(viewport)
      await installFixtures(page, { value: 20 }, { eligibleCount: 5 })
      await page.goto('/')
      const nav = page.getByLabel(viewport.width < 768 ? 'Mobile navigation' : 'Desktop navigation', { exact: true })
      const main = page.locator('[data-authenticated-shell] > main')
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await expect(nav).toBeVisible()
      const before = await main.boundingBox()
      expect(before).not.toBeNull()
      // Only the exact injected auth response is expected; every other health
      // error retains the default fixture's failure behavior.
      const authUrl = new URL('/api/v2/auth/me', page.url()).href
      allowExpectedBrowserFailures.allow(...(failure === '503' ? [
        { category: 'console' as const, message: `Failed to load resource: the server responded with a status of 503 (Service Unavailable) @ ${authUrl}` },
      ] : [
        { category: 'console' as const, message: `Failed to load resource: net::ERR_TIMED_OUT @ ${authUrl}` },
        { category: 'requestfailed' as const, message: `GET ${authUrl} — net::ERR_TIMED_OUT` },
      ]))
      let failed = false
      let recoveryCount = 0
      let releaseRecovery!: () => void
      const recoveryGate = new Promise<void>(resolve => { releaseRecovery = resolve })
      await page.route('**/api/v2/auth/me', async route => {
        if (failed) {
          await recoveryGate
          recoveryCount += 1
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
      try {
        await overlay.getByRole('button', { name: 'Try again' }).click()
        await expect(overlay.getByRole('button', { name: 'Retrying...' })).toBeDisabled()
        await expect(nav).toBeVisible()
        expect((await main.boundingBox())?.x).toBe(before?.x)
        expect((await main.boundingBox())?.width).toBe(before?.width)
      } finally {
        releaseRecovery()
      }
      await expect(overlay).toBeHidden()
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await expect(main).toBeVisible()
      await expect(nav).toBeVisible()
      expect(recoveryCount).toBeGreaterThan(0)
      expect((await main.boundingBox())?.x).toBe(before?.x)
      expect((await main.boundingBox())?.width).toBe(before?.width)
    })
  }
}
