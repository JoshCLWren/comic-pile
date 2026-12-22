import { setTimeout as delayResponse } from 'node:timers/promises'
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`#7506 never saves a default rating at ${viewport.width}px`, async ({ page }) => {
    await openRollPage(page, viewport)
    let offers = 0
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') {
        offers += 1
        await delayResponse(2000)
      }
      await route.fallback()
    })
    const writes: unknown[] = []
    page.on('request', req => {
      if (req.method() === 'PATCH' && new URL(req.url()).pathname === '/api/v2/issues/10') {
        writes.push(req.postDataJSON())
      }
    })

    await page.getByTestId('main-die-3d').click()
    const save = page.getByTestId('save-and-continue')
    await expect(save).toBeVisible({ timeout: 15000 })
    expect(offers).toBe(1)
    await expect(save).toBeDisabled()
    await expect(save).toHaveAccessibleDescription('Pick a rating first.')
    await expect(page.locator('#rating-value')).toHaveText('–')
    const slider = page.getByRole('slider', { name: /Rating from/ })
    await expect(slider).toHaveAttribute('aria-valuetext', 'No rating yet')
    await expect(page.getByTestId('rating-empty-prompt')).toBeVisible()
    expect(writes).toEqual([])

    await slider.press('ArrowRight')
    await expect(page.locator('#rating-value')).toHaveText('4.5')
    await expect(save).toBeEnabled()
    expect(writes).toEqual([])
    const result = page.waitForResponse(res =>
      res.request().method() === 'PATCH' && new URL(res.url()).pathname === '/api/v2/issues/10',
    )
    await save.click()
    expect((await result).ok()).toBe(true)
    expect(writes).toEqual([expect.objectContaining({ status: 'read', rating: 4.5 })])
  })
}
