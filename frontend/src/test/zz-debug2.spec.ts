import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures } from './rollTransitionFixtures'

test('debug cancel layout first frame', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 20, winner: 3 })
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('cancel-roll')).toBeVisible({ timeout: 15000 })
  await page.evaluate(() => {
    (window as unknown as Record<string, unknown>).__varAtFirstFrame = 'unset'
    requestAnimationFrame(() => {
      const stage = document.querySelector('[data-testid="roll-stage"]')
      ;(window as unknown as Record<string, unknown>).__varAtFirstFrame = stage
        ? stage.style.getPropertyValue('--roll-hero-size')
        : 'nostage'
    })
  })
  await page.getByTestId('cancel-roll').click()
  await page.waitForTimeout(300)
  const v = await page.evaluate(() => (window as unknown as Record<string, unknown>).__varAtFirstFrame)
  console.log('FIRSTFRAME_VAR', JSON.stringify(v))
  await expect(page.getByTestId('roll-stage')).toBeVisible()
})
