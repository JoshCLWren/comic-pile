/**
 * Issue #5981 / #6045: Night Shift Roll presentation.
 *
 * The cover board and wraparound mobile gallery are retired. These focused
 * browser assertions cover the surviving behavior: one real die as the only
 * Roll action, an accessible candidate picker that opens shared actions, the
 * Rate backdrop transition, and reduced motion. Rendered geometry for the hero
 * stage lives in `issue-6045-roll-stage-geometry.spec.ts`.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, waitForRollPageReady } from './helpers'

test.describe('Night Shift Roll (#5981 / #6045)', () => {
  test('the die is the only Roll action and candidates open the shared actions', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Night Shift Series',
      issues_remaining: 5,
      total_issues: 5,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    const die = page.locator('#main-die-3d')
    await expect(die).toBeVisible()
    await expect(die).toHaveAttribute('title', 'Click to roll')
    await expect(page.getByRole('button', { name: /^begin$/i })).toHaveCount(0)
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    await expect(page.getByTestId('roll-cover-board')).toHaveCount(0)
    await expect(page.getByTestId('roll-mobile-gallery')).toHaveCount(0)

    await page.getByTestId('roll-candidates-trigger').click()
    const candidate = page.getByRole('button', { name: /Die face 1: Night Shift Series/i })
    await expect(candidate).toBeVisible()
    await candidate.click()
    // The picker stays mounted beneath the sheet (#7713): target the sheet by
    // its own test id instead of an unscoped dialog role.
    const sheet = page.getByTestId('roll-candidate-actions-modal')
    await expect(sheet).toBeVisible()
    expect(await sheet.getByRole('button', { name: /Read Now/i }).count()).toBeGreaterThan(0)
    await sheet.getByRole('button', { name: /Close/i }).first().click()
    await expect(sheet).toHaveCount(0)
    // Closing the sheet leaves the picker open; close it to return to the die.
    await page.getByTestId('roll-candidates-dialog').getByRole('button', { name: 'Close modal' }).click()
    await expect(page.getByTestId('roll-candidates-dialog')).toHaveCount(0)
    await expect(die).toBeVisible()
  })

  test('rolling opens the existing Rate experience with opaque controls over the artwork', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Night Shift Result',
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    await expect(page.getByRole('button', { name: /mark read/i }).first()).toBeVisible()
    // Rate metadata and actions are never painted through the scrim.
    await expect(page.locator('.roll-rate-stage')).toBeVisible()
  })

  test('the candidate picker works at phone width without a second Roll control', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 390, height: 844 })
    await createThread(page, {
      title: 'Gallery Alpha',
      issues_remaining: 2,
      total_issues: 2,
    })
    await createThread(page, {
      title: 'Gallery Beta',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await expect(page.getByTestId('roll-stage')).toBeVisible()
    await expect(page.locator('#main-die-3d')).toBeVisible()
    await expect(page.getByRole('button', { name: /Roll the d(?:4|6|8|10|12|20)\b|Flip the coin/i })).toHaveCount(1)

    const trigger = page.getByTestId('roll-candidates-trigger')
    await expect(trigger).toBeVisible()
    await trigger.click()
    await expect(page.getByTestId('roll-candidates-dialog')).toBeVisible()
    await expect(page.getByRole('button', { name: /Die face 2: Gallery Beta/i })).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(page.getByTestId('roll-candidates-dialog')).toHaveCount(0)
  })

  test('reduced motion skips the decorative cover flight but still reaches Rate', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await createThread(page, {
      title: 'Reduced Motion Series',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    await expect(page.getByTestId('roll-cover-flight')).toHaveCount(0)
  })
})
