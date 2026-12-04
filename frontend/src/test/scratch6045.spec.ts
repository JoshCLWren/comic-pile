import { expect, test } from '@playwright/test'
import { openRollPage, selectDie } from './rollStageFixtures'
import { projectionSamples, summarizeEnvelope } from './rollStageGeometry'

test('scratch d6 envelope stability', async ({ page }) => {
  test.setTimeout(300000)
  const selectedDie = { value: 6 }
  await openRollPage(page, { width: 1440, height: 900 }, selectedDie)
  await selectDie(page, 6, selectedDie)
  await expect(page.locator('#main-die-3d canvas')).toBeVisible()
  for (let run = 0; run < 6; run += 1) {
    const samples = await projectionSamples(page, { frames: 40, intervalMs: 30 })
    const summary = summarizeEnvelope(samples)
    const worst = samples.reduce((a, b) => (b.extent > a.extent ? b : a))
    console.log(`RUN ${run} env=${summary.envelope.toFixed(4)} faceMin=${summary.faceMin.toFixed(4)} worstBounds=${JSON.stringify(worst.bounds)} frame=${JSON.stringify(worst.frame)} painted=${worst.paintedRatio.toFixed(3)}`)
    console.log('SAMPLES ' + summary.samples.map((v) => v.toFixed(3)).join(','))
    await page.waitForTimeout(200)
  }
})
