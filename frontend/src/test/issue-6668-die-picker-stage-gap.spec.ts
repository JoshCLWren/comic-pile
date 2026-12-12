/**
 * Issue #6668 — Roll on phones: bring the die closer to the controls.
 *
 * One seeded 390px fixture captures both states: the idle stage and the
 * rolling stage reached by clicking the die (the only roll trigger). The
 * vertical gap between the die picker header and the die stage is pinned to
 * the exact tightened mobile layout, and the die bounds must be identical
 * between idle and rolling — ready and rolling use the same stage position.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const PHONE = { width: 390, height: 844 }

// Exact tightened gap at the mobile breakpoint (116px, down from 132px):
// the RollGraphProblemCard wrapper padding-top (pt-2 = 8px; the card itself
// renders nothing for the seeded `ok` reading-graph fixture) + the tag
// filters section (44px row + mb-3 = 56px) + the ThreadPool header row,
// whose tallest item is the min-h-11 Shuffle action (44px) + its mb-2 (8px).
const EXPECTED_GAP_PX = 116

async function measureStage(page: Page) {
  const header = page.getByTestId('roll-header')
  const dieStage = page.getByTestId('roll-stage')
  const die = page.getByTestId('main-die-3d')

  const headerBox = await header.boundingBox()
  const stageBox = await dieStage.boundingBox()
  const dieBox = await die.boundingBox()

  expect(headerBox, 'roll header must be measurable').not.toBeNull()
  expect(stageBox, 'die stage must be measurable').not.toBeNull()
  expect(dieBox, 'die must be measurable').not.toBeNull()

  const gap = stageBox!.y - (headerBox!.y + headerBox!.height)
  return { gap, dieBox: dieBox! }
}

test('390px idle and rolling die share the tightened gap and identical die bounds (#6668)', async ({ page }) => {
  const selectedDie = { value: 6 }
  await openRollPage(page, PHONE, selectedDie)

  const header = page.getByTestId('roll-header')
  const die = page.getByTestId('main-die-3d')
  await expect(header).toBeVisible()
  await expect(header.locator('#die-selector')).toBeVisible()
  await expect(die).toBeVisible()
  await expect(die).toHaveAttribute('aria-busy', 'false')
  // The tag filters section renders after its async read settles and pushes
  // the stage down; measure only the settled layout, never the transient one.
  await expect(page.getByTestId('roll-tag-filters')).toBeVisible()

  const idle = await measureStage(page)
  expect(Math.round(idle.gap), `idle gap must be exactly ${EXPECTED_GAP_PX}px`).toBe(EXPECTED_GAP_PX)

  // The die is the only roll trigger: clicking it enters the rolling state
  // on the same seeded fixture, without the stage moving.
  await die.click()
  await expect(die).toHaveAttribute('aria-busy', 'true', { timeout: 5000 })

  const rolling = await measureStage(page)
  expect(Math.round(rolling.gap), `rolling gap must be exactly ${EXPECTED_GAP_PX}px`).toBe(EXPECTED_GAP_PX)
  expect(rolling.dieBox, 'die bounds must be identical between idle and rolling').toEqual(idle.dieBox)
})
