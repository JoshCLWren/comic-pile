/**
 * Issue #7247 — roll → open the selected comic → cancel must immediately
 * restore the full die layout on a remounted Roll stage, even while a
 * background eligible/die-state refresh is still delayed.
 *
 * The d20 has 20 candidates and the offer resolves to face 3 (the selected
 * comic). The post-roll die-state / eligible-issue-ids reads are held, so
 * the retained pool is the only data available while the refresh is
 * pending. The spec asserts the normal stage/die/candidates geometry in
 * that window, then the reconciled pool after the hold is released.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures } from './rollTransitionFixtures'

interface StageGeometry {
  stageVar: string
  dieZone: { width: number; height: number } | null
  candidates: { width: number; height: number } | null
}

async function measureStage(page: Page): Promise<StageGeometry | null> {
  return page.evaluate(() => {
    const stage = document.querySelector<HTMLDivElement>('[data-testid="roll-stage"]')
    if (!stage) return null
    const box = (selector: string | null) => {
      const node = selector ? document.querySelector(selector) : null
      if (!node) return null
      const rect = node.getBoundingClientRect()
      return { width: rect.width, height: rect.height }
    }
    return {
      stageVar: getComputedStyle(stage).getPropertyValue('--roll-hero-size'),
      dieZone: box('.roll-die-hero .roll-dice-zone'),
      candidates: box('[data-testid="roll-candidates-trigger"]'),
    }
  })
}

async function gotoRollIdle(page: Page, viewport: { width: number; height: number }): Promise<void> {
  await page.setViewportSize(viewport)
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()
}

test.describe('issue #7247 cancel restores the full die layout', () => {
  for (const viewport of [
    { name: 'mobile-390x844', width: 390, height: 844 },
    { name: 'desktop-1440x900', width: 1440, height: 900 },
  ] as const) {
    test(`cancel restores the normal layout while the background refresh is delayed (${viewport.name})`, async ({ page }) => {
      let releaseHold: () => void = () => undefined
      const holdGate = new Promise<void>((resolve) => {
        releaseHold = resolve
      })
      const hold = { paths: ['/roll/die-state', '/roll/eligible-issue-ids'], promise: holdGate }
      const { offers, rateWrites, heldRefreshes } = await installFixtures(page, { die: 20, winner: 3, hold })
      await gotoRollIdle(page, viewport)
      await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (20)')
      // d20 with 20 candidates; the offer resolves to face 3 (the selected comic).
      await page.getByTestId('main-die-3d').click()
      // The selected comic's rating workspace opens with the cancel action.
      await expect(page.getByTestId('cancel-roll')).toBeVisible({ timeout: 15000 })
      expect(offers).toHaveLength(1)

      // The post-roll die-state / eligible-issue-ids reads are now held, so
      // the board keeps the retained pool while the refresh is pending.
      await page.getByTestId('cancel-roll').click()

      // Immediately after the dismissal transition the remounted stage must
      // already carry the full normal geometry: no 0px hero size, a fully
      // sized die zone, and the Candidates control visible.
      const geometry = await measureStage(page)
      expect(geometry).not.toBeNull()
      expect(geometry!.stageVar).not.toBe('0px')
      expect(geometry!.stageVar).not.toBe('')
      expect(geometry!.dieZone).not.toBeNull()
      expect(geometry!.dieZone!.width).toBeGreaterThan(0)
      expect(geometry!.dieZone!.height).toBeGreaterThan(0)
      expect(geometry!.candidates).not.toBeNull()
      expect(geometry!.candidates!.height).toBeGreaterThan(0)

      // The die stays interactive while the refresh is still delayed.
      await expect.poll(() => heldRefreshes.length).toBeGreaterThan(0)
      await expect(page.getByTestId('cancel-roll')).toHaveCount(0)
      const die = page.getByTestId('main-die-3d')
      await expect(die).toBeEnabled()
      await die.click()
      await expect.poll(() => offers.length).toBe(2)
      await expect(page.getByTestId('cancel-roll')).toBeVisible()
      await page.getByTestId('cancel-roll').click()
      await expect(die).toBeEnabled()
      expect(rateWrites).toEqual([])

      // Release the held refresh: the pool reconciles without resurrecting
      // the cancelled rating workspace.
      releaseHold()
      await expect(page.locator('[data-roll-pool]')).toHaveAttribute('aria-busy', 'false')
      const settled = await measureStage(page)
      expect(settled).not.toBeNull()
      expect(settled!.stageVar).not.toBe('0px')
      expect(settled!.dieZone).not.toBeNull()
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await expect(page.getByTestId('cancel-roll')).toHaveCount(0)
      await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (20)')
    })
  }
})
