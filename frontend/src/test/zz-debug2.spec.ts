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
      stageRect: stage.getBoundingClientRect().toJSON(),
      meta: document.querySelector('[data-testid="roll-candidates-trigger"]')?.getBoundingClientRect().toJSON(),
    }
  })
}

test('debug cancel layout', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 20, winner: 3 })
  await page.context().route('**/v2/ambientCovers', async (route) => {
    await route.fulfill({ json: { items: [], next_page_token: null } })
  })
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('cancel-roll')).toBeVisible({ timeout: 15000 })
  console.log('OFFERS', JSON.stringify(offers))
  // sample geometry while in rating view
  console.log('GEO1', JSON.stringify(await sampleStage(page)))
  await page.getByTestId('cancel-roll').click()
  // immediately sample
  console.log('GEO2', JSON.stringify(await sampleStage(page)))
  await page.waitForTimeout(500)
  console.log('GEO3', JSON.stringify(await sampleStage(page)))
  await expect(page.getByTestId('roll-stage')).toBeVisible()
})
