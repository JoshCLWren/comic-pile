import { expect } from '@playwright/test'
import { mkdirSync } from 'node:fs'
import { test } from './fixtures'
import { openRollPage, selectDie } from './rollStageFixtures'

const TARGET = process.env.EVIDENCE_DIR ?? '/tmp/opencode/iss6045-evidence'

test('capture issue 6045 framing evidence', async ({ page }) => {
  test.setTimeout(180_000)
  mkdirSync(TARGET, { recursive: true })
  await page.emulateMedia({ reducedMotion: 'reduce' })
  const label = process.env.EVIDENCE_LABEL ?? 'current'
  for (const viewport of [
    { name: 'desktop-1440x900', width: 1440, height: 900 },
    { name: 'mobile-390x844', width: 390, height: 844 },
  ]) {
    for (const die of [6, 4, 20]) {
      const selectedDie = { value: 6 }
      await openRollPage(page, viewport, selectedDie)
      await selectDie(page, die, selectedDie)
      await expect(
        page.locator('[data-testid="main-die-3d"] canvas, [data-testid="dice-3d-fallback"]').first(),
      ).toBeVisible()
      await page.waitForTimeout(500)
      await page.screenshot({
        path: `${TARGET}/${label}-d${die}-${viewport.name}.png`,
        fullPage: false,
      })
      await page.goto('/', { waitUntil: 'domcontentloaded' })
    }
  }
})
