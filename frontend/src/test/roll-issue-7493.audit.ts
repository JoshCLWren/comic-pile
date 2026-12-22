import { setTimeout as delay } from 'node:timers/promises'
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`a delayed offer explains snoozing before the reader chooses at ${viewport.width}px (#7493)`, async ({ page }) => {
    await page.route('**/api/v2/roll/offer*', async (route) => {
      if (route.request().method() === 'POST') {
        // Inject the owner’s network latency; DOM assertions wait for the real UI.
        await delay(2000)
      }
      await route.fallback()
    })
    await openRollPage(page, viewport)

    await Promise.all([
      page.waitForResponse((response) =>
        new URL(response.url()).pathname === '/api/v2/roll/offer'
        && response.request().method() === 'POST'
        && response.ok(),
      ),
      page.getByTestId('main-die-3d').click(),
    ])
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
    const snooze = page.getByRole('button', { name: 'Snooze & roll again', exact: true })
    const cancel = page.getByRole('button', { name: 'Cancel roll', exact: true })
    const explanation = 'This series stays out of rolls until tomorrow.'
    const note = page.getByText(explanation, { exact: true })
    await expect(snooze).toBeEnabled()
    await expect(cancel).toBeEnabled()
    await expect(snooze).toHaveAccessibleDescription(explanation)
    await note.scrollIntoViewIfNeeded()
    await expect(snooze).toBeInViewport({ ratio: 1 })
    await expect(note).toBeInViewport({ ratio: 1 })
  })
}
