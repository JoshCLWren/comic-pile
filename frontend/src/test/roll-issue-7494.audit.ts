/**
 * #7494 browser audit: Roll again plays on the first roll's full-size stage.
 *
 * The real app opens on deterministic fixtures. The first roll settles on the
 * result. Roll again holds `POST /api/v2/roll/offer` for 2 s. While it waits,
 * the die must be the same size as the first roll's die, sit inside the
 * viewport, and show its art or its loading state, never a bare die. The old
 * result controls stay hidden and inert while it plays.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const OFFER_DELAY_MS = 2000
const SIZE_TOLERANCE_PX = 2

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

interface DieSample {
  width: number
  height: number
  left: number
  right: number
  top: number
  bottom: number
  textured: boolean
  scrollWidth: number
  innerWidth: number
  /** True while Roll again plays: the old result is still hidden. */
  rerolling: boolean
}

/** Hold every offer after the first for 2 s, then answer from the fixtures. */
async function delayRerollOffer(page: Page): Promise<{ offers: number }> {
  const state = { offers: 0 }
  await page.route('**/api/v2/roll/offer', async (route) => {
    state.offers += 1
    if (state.offers > 1) await new Promise((resolve) => setTimeout(resolve, OFFER_DELAY_MS))
    return route.fallback()
  })
  return state
}

/** Read the main die box and its texture state inside the page. */
async function sampleDie(page: Page): Promise<DieSample> {
  return page.evaluate(() => {
    const die = document.querySelector('#main-die-3d')
    if (!die) throw new Error('main die is not mounted')
    const box = die.getBoundingClientRect()
    const art = die.querySelector('.dice-3d') ?? die.closest('.dice-3d')
    const artState = art?.getAttribute('data-art-ready')
    // Textured: the art is ready, or the die shows its loading state, or it has no art layer.
    const textured = artState == null || artState === 'true' || Boolean(art?.classList.contains('dice-3d-loading'))
    return {
      width: box.width,
      height: box.height,
      left: box.left,
      right: box.right,
      top: box.top,
      bottom: box.bottom,
      textured,
      scrollWidth: document.scrollingElement?.scrollWidth ?? 0,
      innerWidth: window.innerWidth,
      rerolling: document.querySelector('[data-testid="roll-rate-stage"]')?.hasAttribute('hidden') ?? false,
    }
  })
}

for (const viewport of VIEWPORTS) {
  test(`#7494 Roll again uses the first roll's stage at ${viewport.name}`, async ({ page }) => {
    const offers = await delayRerollOffer(page)
    await openRollPage(page, viewport)

    const die = page.locator('#main-die-3d')
    await expect(die).toBeVisible()
    const first = await sampleDie(page)
    await die.click()

    const rerollButton = page.getByTestId('reroll-offer')
    await expect(rerollButton).toBeVisible({ timeout: 15_000 })
    await expect(rerollButton).toBeEnabled()

    await rerollButton.click()

    // While the offer is held: same stage, same die size, old result hidden and inert.
    const rateStage = page.getByTestId('roll-rate-stage')
    await expect(rateStage).toBeHidden()
    expect(await rateStage.getAttribute('inert')).not.toBeNull()
    await expect(page.getByTestId('roll-reroll-die')).toHaveCount(0)
    await expect(page.locator('#main-die-3d')).toHaveCount(1)
    await expect(die).toBeVisible()

    // Sample until the held offer answers. Only samples taken while the old
    // result is still hidden count, so slow runners cannot skew the result.
    const samples: DieSample[] = []
    for (let i = 0; i < 8; i += 1) {
      const sample = await sampleDie(page)
      if (!sample.rerolling) break
      samples.push(sample)
      await page.waitForTimeout(150)
    }
    expect(samples.length).toBeGreaterThanOrEqual(3)
    for (const sample of samples) {
      expect(Math.abs(sample.width - first.width)).toBeLessThanOrEqual(SIZE_TOLERANCE_PX)
      expect(Math.abs(sample.height - first.height)).toBeLessThanOrEqual(SIZE_TOLERANCE_PX)
      expect(sample.left).toBeGreaterThanOrEqual(-1)
      expect(sample.right).toBeLessThanOrEqual(viewport.width + 1)
      expect(sample.top).toBeGreaterThanOrEqual(-1)
      expect(sample.bottom).toBeLessThanOrEqual(viewport.height + 1)
      expect(sample.scrollWidth).toBeLessThanOrEqual(sample.innerWidth)
      expect(sample.textured).toBe(true)
    }
    // The die settles and the new result returns, live again.
    await expect(rateStage).toBeVisible({ timeout: OFFER_DELAY_MS + 15_000 })
    expect(await rateStage.getAttribute('inert')).toBeNull()
    expect(offers.offers).toBe(2)
  })
}
