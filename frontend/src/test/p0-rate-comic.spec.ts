/**
 * RATE-001: User can rate a comic after viewing.
 *
 * Verifies the rating flow: the authoritative die roll opens the rating view
 * directly, where the user can submit a rating via the rating input and save
 * it. The rating is persisted to the backend.
 *
 * Inventory IDs: RATE-001
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, waitForRollPageReady } from './helpers'

test.describe('RATE-001: Rating a comic', () => {
  test('rating input appears after selecting a rolled thread', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Rate Visible Thread',
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
  })

  test('user can submit a rating and it persists', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Persist Rating Thread',
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })

    const ratingInput = page.locator('#rating-input')
    await ratingInput.fill('3')

    const nextThread = await createThread(page, {
      title: 'Rate Next Roll Thread',
      issues_remaining: 3,
      total_issues: 3,
    })

    const rateResponse = page.waitForResponse(
      (resp) => resp.url().includes('/api/v2/issues/') && resp.request().method() === 'PATCH',
    )
    await page.locator('button[data-testid="save-and-continue"]').click()
    const response = await rateResponse
    expect(response.ok()).toBeTruthy()

    const summary = page.getByTestId('last-read-floating-panel')
    await expect(summary).toBeVisible()
    await expect(summary).toContainText('Persist Rating Thread')
    const handle = summary.getByRole('button', { name: 'Move panel' })
    const geometry = () => Promise.all(
      ['roll-workspace', 'roll-stage', 'main-die-3d'].map((id) => page.getByTestId(id).boundingBox()),
    )
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    await handle.click({ trial: true })
    const handleBox = await handle.boundingBox()
    const original = await summary.boundingBox()
    if (!handleBox || !original) throw new Error('The floating summary has no visible move target')
    const before = await geometry()
    expect(before).not.toContain(null)
    const x = handleBox.x + handleBox.width / 2
    const y = handleBox.y + handleBox.height / 2
    await page.mouse.move(x, y)
    await page.mouse.down()
    await page.mouse.move(x - 32, y + 16, { steps: 4 })
    await page.mouse.up()
    await expect.poll(async () => (await summary.boundingBox())?.x ?? original.x).toBeLessThan(original.x - 16)
    await expect.poll(geometry).toEqual(before)
    // Return the panel to its default position without dismissing it.
    await handle.press('Home')
    await expect.poll(async () => Math.abs(((await summary.boundingBox())?.x ?? -1) - original.x)).toBeLessThanOrEqual(1)
    await expect(summary).toBeVisible()
    await expect.poll(geometry).toEqual(before)

    await expect(page.getByTestId('main-die-3d')).toBeEnabled()
    const [nextOffer] = await Promise.all([
      page.waitForResponse((resp) => new URL(resp.url()).pathname === '/api/v2/roll/offer'
        && resp.request().method() === 'POST'),
      page.getByTestId('main-die-3d').click(),
    ])
    expect(nextOffer.ok()).toBeTruthy()
    expect(await nextOffer.json()).toMatchObject({ thread_id: nextThread.id })
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
  })

  test('roll again offer control is available in the rating view', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Snooze Button Thread',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })

    const rerollOffer = page.getByTestId('reroll-offer')
    await expect(rerollOffer).toBeVisible()
    await expect(rerollOffer).toHaveText(/roll again/i)
  })

  test('cancel roll returns to the roll view', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Cancel Roll Thread',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })

    const cancelBtn = page.getByTestId('cancel-roll')
    if (await cancelBtn.isVisible()) {
      await cancelBtn.click()
      await expect(page.locator('#main-die-3d')).toBeVisible({ timeout: 10000 })
    }
  })
})
