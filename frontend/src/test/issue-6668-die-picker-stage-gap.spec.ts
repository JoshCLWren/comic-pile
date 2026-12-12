/**
 * Issue #6668 — Roll on phones: bring the die closer to the controls.
 *
 * The die picker (in RollHeader) and the die stage (in ThreadPool/RollStage)
 * should have reduced vertical space at the mobile breakpoint. This test
 * measures the gap between the header (containing die picker) and the die stage.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const PHONE = { width: 390, height: 844 }

test('vertical gap between die picker (header) and die stage is tightened at mobile breakpoint (#6668)', async ({ page }) => {
  const selectedDie = { value: 6 }
  await openRollPage(page, PHONE, selectedDie)

  // Find the Roll header (contains die picker) and the die stage. Scope to
  // the dedicated test id so other <header> elements on the page cannot be
  // measured by mistake.
  const header = page.getByTestId('roll-header')
  const dieStage = page.getByTestId('roll-stage')

  await expect(header).toBeVisible()
  await expect(header.locator('#die-selector')).toBeVisible()
  await expect(dieStage).toBeVisible()

  // Measure the gap between the bottom of header and top of die stage
  const headerBox = await header.boundingBox()
  const stageBox = await dieStage.boundingBox()

  expect(headerBox).not.toBeNull()
  expect(stageBox).not.toBeNull()

  if (headerBox && stageBox) {
    const gap = stageBox.y - (headerBox.y + headerBox.height)
    console.log(`Header bottom: ${headerBox.y + headerBox.height}`)
    console.log(`Die stage top: ${stageBox.y}`)
    console.log(`Vertical gap: ${gap}px`)

    // The gap should be tightened on mobile (reduced from ~132px to ~116px via:
    // - pt-4 -> pt-2 on ReadingGraphProblemCard wrapper (8px)
    // - mb-4 -> mb-2 on ThreadPool pool header (8px)
    // This test verifies the gap is in the tightened range.
    expect(gap).toBeLessThanOrEqual(130) // generous upper bound for tightened layout
    expect(gap).toBeGreaterThanOrEqual(0) // no overlap
  }
})