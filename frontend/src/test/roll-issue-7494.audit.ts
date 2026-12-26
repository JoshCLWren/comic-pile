/**
 * #7494 browser audit: Roll again plays on the first roll's full-size stage.
 *
 * The real app opens on deterministic fixtures. The first roll settles on the
 * result. Roll again holds `POST /api/v2/roll/offer` for 2 virtual seconds. While it waits,
 * the die must be the same size as the first roll's die, sit inside the
 * viewport, and show its art or its loading state, never a bare die. The old
 * result controls stay hidden and inert while it plays.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { openRollPage } from './rollStageFixtures'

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
    await page.clock.install()
    await openRollPage(page, viewport)

    const [initialOffer, reroll] = await gateRollOffers(page, 2)
    initialOffer.release()
    const die = page.locator('#main-die-3d')
    await expect(die).toBeVisible()
    const first = await sampleDie(page)
    await die.click()
    await initialOffer.requested

    const rerollButton = page.getByTestId('reroll-offer')
    await expect(rerollButton).toBeVisible({ timeout: 15_000 })
    await expect(rerollButton).toBeEnabled()

    await rerollButton.click()
    await reroll.requested

    // While the offer is held: same stage, same die size, old result hidden and inert.
    const rateStage = page.getByTestId('roll-rate-stage')
    try {
      await expect(rateStage).toBeHidden()
      expect(await rateStage.getAttribute('inert')).not.toBeNull()
      await expect(page.getByTestId('roll-reroll-die')).toHaveCount(0)
      await expect(die).toHaveCount(1)
      await expect(die).toBeVisible()

      // Exercise eight animation intervals across the pending offer. The
      // fixture cannot deliver a response until every sample has been checked.
      for (let frame = 0; frame < 8; frame += 1) {
        await page.clock.runFor(250)
        const sample = await sampleDie(page)
        expect(sample.rerolling).toBe(true)
        expect(Math.abs(sample.width - first.width)).toBeLessThanOrEqual(SIZE_TOLERANCE_PX)
        expect(Math.abs(sample.height - first.height)).toBeLessThanOrEqual(SIZE_TOLERANCE_PX)
        expect(sample.left).toBeGreaterThanOrEqual(-1)
        expect(sample.right).toBeLessThanOrEqual(viewport.width + 1)
        expect(sample.top).toBeGreaterThanOrEqual(-1)
        expect(sample.bottom).toBeLessThanOrEqual(viewport.height + 1)
        expect(sample.scrollWidth).toBeLessThanOrEqual(sample.innerWidth)
        expect(sample.textured).toBe(true)
      }
    } finally {
      reroll.release()
      // Advance the fake clock so the released response is processed (timers/RAF).
      // Keep it controlled so a later held offer in the same test can runFor() again.
      await page.clock.fastForward(5_000)
    }
    // The die settles and the new result returns, live again.
    await expect(rateStage).toBeVisible({ timeout: 15_000 })
    expect(await rateStage.getAttribute('inert')).toBeNull()
  })
}
