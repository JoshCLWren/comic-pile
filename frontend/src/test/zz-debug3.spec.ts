import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures } from './rollTransitionFixtures'

test('debug request log', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 20, winner: 3 })
  page.on('request', (r) => {
    const u = new URL(r.url())
    if (u.pathname.includes('/api')) console.log('REQ', r.method(), u.pathname + u.search)
  })
  page.on('requestfinished', (r) => {
    const u = new URL(r.url())
    if (u.pathname.includes('/api')) console.log('DONE', r.method(), u.pathname)
  })
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('cancel-roll')).toBeVisible({ timeout: 15000 })
  await page.getByTestId('cancel-roll').click()
  await page.waitForTimeout(1000)
})
