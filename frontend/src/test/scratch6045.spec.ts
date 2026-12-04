import { expect, test } from '@playwright/test'
import { DICE, openRollPage, selectDie } from './rollStageFixtures'
import { projectionSamples, summarizeEnvelope } from './rollStageGeometry'

test('scratch dense envelope matrix', async ({ page }) => {
  test.setTimeout(900000)
  for (const viewport of [
    { name: 'desktop-1440x900', width: 1440, height: 900 },
    { name: 'mobile-390x844', width: 390, height: 844 },
    { name: 'narrow-320x568', width: 320, height: 568 },
  ]) {
    for (const die of DICE) {
      const selectedDie = { value: 6 }
      await openRollPage(page, viewport, selectedDie)
      await selectDie(page, die, selectedDie)
      await expect(page.locator('#main-die-3d canvas')).toBeVisible()
      const samples = await projectionSamples(page, { frames: 55, intervalMs: 40 })
      const summary = summarizeEnvelope(samples)
      const top = [...summary.samples].sort((a, b) => b - a).slice(0, 4).map((v) => v.toFixed(3))
      console.log(
        `ENV ${viewport.name} d${die} max=${summary.envelope.toFixed(3)} faceMin=${summary.faceMin.toFixed(3)} top=${top.join(',')} clipped=${summary.clipped} margin=${summary.edgeMargin.toFixed(1)}`,
      )
      await page.goto('/', { waitUntil: 'domcontentloaded' })
    }
  }
})
