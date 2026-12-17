import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures } from './rollTransitionFixtures'

async function sampleStage(page: Page) {
  return page.evaluate(() => {
    const stage = document.querySelector('[data-testid="roll-stage"]')
    if (!stage) return { found: false }
    return {
      found: true,
      var: stage.style.getPropertyValue('--roll-hero-size'),
      zone: document.querySelector('.roll-die-hero .roll-dice-zone')?.getBoundingClientRect().toJSON(),
    }
  })
}

test('debug cancel layout', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 20, winner: 3 })
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('cancel-roll')).toBeVisible({ timeout: 15000 })
  // synchronously click cancel via JS and sample the freshly remounted stage
  const res = await page.evaluate(() => {
    const btn = document.querySelector('[data-testid="cancel-roll"]')
    if (!btn) return { missing: true }
    btn.click()
    const stage = document.querySelector('[data-testid="roll-stage"]')
    return { hasStage: stage != null, var: stage ? stage.style.getPropertyValue('--roll-hero-size') : 'nostage' }
  })
  console.log('RES', JSON.stringify(res))
  console.log('GEO', JSON.stringify(await sampleStage(page)))
  await page.waitForTimeout(500)
  console.log('GEO3', JSON.stringify(await sampleStage(page)))
})
