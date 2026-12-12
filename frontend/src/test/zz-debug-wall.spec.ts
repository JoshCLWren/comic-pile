import { expect, test } from '@playwright/test'
import { openRollPage } from './rollStageFixtures'

test('debug wall geometry through roll and rating', async ({ page }) => {
  const cover = 'data:image/svg+xml;utf8,' + encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="#445566"/></svg>')
  const showcase = { scenes: [1, 2].map((n) => ({
    canonical_creator_key: 'creator:' + n,
    display_name: 'Creator ' + n,
    average_rating: 8,
    ratings_count: 12,
    coverage: {},
    issues: Array.from({ length: 8 }, (_, i) => ({ issue_id: n * 100 + i, issue_number: String(i + 1), thread_id: n, thread_title: 'T' + n, effective_rating: 9, cover_url: cover })),
  })), fallback: { issues: [] } }
  await openRollPage(page, { width: 1440, height: 900 }, { value: 20 }, { showcase })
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
