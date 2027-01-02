/**
 * Issue #2197 / #5981: Roll primary-action hierarchy.
 *
 * The #2197 finding removed a competing solid "Pick manually" button. Night
 * Shift (#5981) goes one step further: the die itself is the only Roll action,
 * with a tooltip and accessible name, and no separate BEGIN/ROLL button may
 * reintroduce the ambiguity. "Pick manually" stays demoted in the header.
 *
 * These are rendered-behavior assertions (accessible names, tooltips and
 * computed styles), not class-string checks.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, waitForRollPageReady } from './helpers'
import { rollMoreActionsTrigger } from './rollMoreActions'

async function computedBackground(page: Page, selector: string): Promise<string> {
  return page.locator(selector).evaluate((el) => getComputedStyle(el).backgroundColor)
}

test.describe('Roll primary-action hierarchy (#2197, #5981)', () => {
  test('the die is the sole Roll action and manual pick stays secondary', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Primary Action Thread',
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    const die = page.locator('#main-die-3d')
    await expect(die).toBeVisible()
    await expect(die).toHaveAttribute('title', 'Click to roll')
    await expect(die).toHaveAccessibleName(/^Roll the d(?:4|6|8|10|12|20)$/)

    // No parallel BEGIN / ROLL CTA may own the happy path.
    await expect(page.getByRole('button', { name: /^begin$/i })).toHaveCount(0)
    await expect(page.getByRole('button', { name: /roll again$/i })).toHaveCount(0)

    // Pick manually now sits in the quiet More Roll actions menu (#6939).
    const pick = rollMoreActionsTrigger(page)
    await expect(pick).toBeVisible()
    const pickBg = await computedBackground(page, '[data-testid="roll-header-overflow"]')
    // Demoted: the menu trigger carries no solid fill beside the die.
    expect(pickBg).toBe('rgba(0, 0, 0, 0)')

    const dieOpacity = await die.evaluate((el) => Number(getComputedStyle(el).opacity))
    expect(dieOpacity).toBeGreaterThan(0.85)
  })

  test('clicking the die rolls and the die reflects the rolling state', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Keyboard Roll Thread',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    const die = page.locator('#main-die-3d')
    await expect(die).toBeEnabled()
    // Hold the offer so the rolling state stays on screen long enough to read.
    let release!: () => void
    const held = new Promise<void>((resolve) => { release = resolve })
    await page.route('**/api/v2/roll/offer', async (route) => {
      await held
      await route.fallback()
    })
    await die.click()
    await expect(die).toBeDisabled({ timeout: 3000 })
    release()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
  })

  test('pressing Enter on the focused die triggers a roll', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Enter Roll Thread',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    const die = page.locator('#main-die-3d')
    await die.focus()
    await expect(die).toBeFocused()
    await page.keyboard.press('Enter')
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
  })
})
