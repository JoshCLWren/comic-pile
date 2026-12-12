import { expect, test } from '@playwright/test'
import { openRollPage } from './rollStageFixtures'

test('debug wall geometry through roll and rating', async ({ page }) => {
  await openRollPage(page, { width: 1440, height: 900 }, { value: 20 })
  const wall = page.getByTestId('creator-showcase-wall')
  await expect(wall).toBeVisible()
  const read = () =>
    page.evaluate(() => {
      const stage = document.querySelector('[data-testid="roll-stage"]')
      const wallEl = document.querySelector('[data-testid="creator-showcase-wall"]')
      return {
        stage: stage ? { w: stage.clientWidth, h: stage.clientHeight } : null,
        wall: wallEl ? getComputedStyle(wallEl).display : 'ABSENT',
      }
    })
  console.log('IDLE', JSON.stringify(await read()))
  await page.locator('#main-die-3d').click()
  await page.waitForTimeout(400)
  console.log('ROLLING', JSON.stringify(await read()))
  await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
  console.log('RATING', JSON.stringify(await read()))
  expect(true).toBe(true)
})
