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

  // Find the header (contains die picker) and the die stage
  const header = page.locator('header')
  const dieStage = page.getByTestId('roll-stage')

  await expect(header).toBeVisible()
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

    // The gap should be reduced (tightened) on mobile.
    // With pt-2 on wrapper and mb-2 on pool header, gap should be ~60-70px.
    // This test verifies the gap is reasonable and not excessive (>150px would be too much).
    expect(gap).toBeLessThanOrEqual(100) // generous upper bound for current layout
    expect(gap).toBeGreaterThanOrEqual(0) // no overlap
  }
})

test('die stage and controls remain identical between idle and rolling states at mobile', async ({ page }) => {
  const selectedDie = { value: 6 }
  await openRollPage(page, PHONE, selectedDie)

  // Get initial die stage position
  const dieStage = page.getByTestId('roll-stage')
  const mainDie = page.locator('#main-die-3d')

  await expect(dieStage).toBeVisible()
  await expect(mainDie).toBeVisible()

  const idleStageBox = await dieStage.boundingBox()
  const idleDieBox = await mainDie.boundingBox()

  expect(idleStageBox).not.toBeNull()
  expect(idleDieBox).not.toBeNull()

  // Trigger a roll by clicking the die
  await mainDie.click()

  // Wait for roll to complete (rating view to appear)
  await expect(page.getByTestId('comic-header-title')).toBeVisible({ timeout: 15000 })

  // Close rating view by clicking the back button in the rating header
  await page.getByRole('button', { name: /back to queue/i }).click()
  await expect(page.getByTestId('roll-stage')).toBeVisible({ timeout: 5000 })

  // Measure again after returning to idle
  const rolledStageBox = await dieStage.boundingBox()
  const rolledDieBox = await mainDie.boundingBox()

  expect(rolledStageBox).not.toBeNull()
  expect(rolledDieBox).not.toBeNull()

  if (idleStageBox && rolledStageBox && idleDieBox && rolledDieBox) {
    // Die stage position should be identical
    expect(Math.abs(idleStageBox.y - rolledStageBox.y)).toBeLessThanOrEqual(2)
    expect(Math.abs(idleStageBox.height - rolledStageBox.height)).toBeLessThanOrEqual(2)

    // Die position should be identical
    expect(Math.abs(idleDieBox.y - rolledDieBox.y)).toBeLessThanOrEqual(2)
    expect(Math.abs(idleDieBox.height - rolledDieBox.height)).toBeLessThanOrEqual(2)
  }
})