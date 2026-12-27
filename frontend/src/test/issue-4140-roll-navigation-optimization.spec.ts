/**
 * Issue #4140: Roll → Queue navigation optimization.
 *
 * Acceptance contract (from the issue): after rolling and navigating to Queue
 * via the "Back to My Comics" button, no HTTP request should be made to
 * `/api/v2/roll/eligible-issue-ids` during navigation. When returning to Roll,
 * the pending selection should be preserved without a stale empty-dice flash.
 *
 * This test verifies:
 * 1. When leaving Roll via the back to queue button, no HTTP request is made to `/api/v2/roll/eligible-issue-ids`
 * 2. When returning to Roll after navigating away, the pending selection is preserved
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, waitForQueueReady } from './helpers'

test.describe('Issue #4140: Roll → Queue navigation optimization', () => {
  test('Back to Queue button does not trigger Roll pool HTTP request', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const title = 'Navigation Optimization Thread'
    await createThread(page, {
      title,
      issues_remaining: 3,
      total_issues: 3,
    })

    // Track the scoped Roll pool read across the navigation.
    let eligibleRequests = 0
    page.on('request', (request) => {
      if (new URL(request.url()).pathname === '/api/v2/roll/eligible-issue-ids') eligibleRequests += 1
    })

    // 1. Roll once to enter the rating view
    await gotoRollPage(page)
    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 20000 })
    
    // The scoped pool was read while Roll mounted.
    const beforeNavigation = eligibleRequests
    expect(beforeNavigation).toBeGreaterThan(0)

    // 2. Click the "Back to My Comics" button
    await page.getByTestId('roll-back-to-queue').click()

    // Wait for navigation to complete
    await waitForQueueReady(page)

    // 3. Navigation is not resolution: it must not refetch the Roll pool.
    expect(eligibleRequests).toBe(beforeNavigation)

    // 4. Navigate back to Roll
    await page.getByRole('link', { name: 'Roll page' }).click()
    await expect(page.getByTestId('rating-view-top')).toBeVisible({ timeout: 20000 })

    // 5. Verify the pending selection is preserved (no stale empty-dice flash)
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 20000 })
    const heading = page.locator('[data-testid="comic-header-title"]')
    await expect(heading).toContainText(title)

    // 6. Returning to Roll remounts the scoped reads.
    expect(eligibleRequests).toBeGreaterThan(beforeNavigation)
  })

  test('Back to Queue preserves pending selection for #3761 regression', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const title = 'Pending Selection Thread'
    await createThread(page, {
      title,
      issues_remaining: 2,
      total_issues: 2,
    })

    // 1. Roll once to enter the rating view
    await gotoRollPage(page)
    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 20000 })
    
    // 2. Start rating but don't save
    await page.locator('#rating-input').evaluate((el, value) => {
      // SAFETY: Playwright passes a generic Element; the rating input is an <input>.
      (el as HTMLInputElement).value = value
      el.dispatchEvent(new Event('input', { bubbles: true }))
      el.dispatchEvent(new Event('change', { bubbles: true }))
    }, '4')
    
    // 3. Click the "Back to My Comics" button
    await page.getByTestId('roll-back-to-queue').click()
    
    // Wait for navigation to complete
    await waitForQueueReady(page)
    
    // 4. Navigate back to Roll
    await page.getByRole('link', { name: 'Roll page' }).click()
    await expect(page.getByTestId('rating-view-top')).toBeVisible({ timeout: 20000 })
    
    // 5. Verify the pending selection is preserved (rating input should be visible)
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 20000 })
    const heading = page.locator('[data-testid="comic-header-title"]')
    await expect(heading).toContainText(title)
    
    // 6. Verify the save button is still available (indicating pending read is preserved)
    await expect(page.getByTestId('save-and-continue')).toBeVisible()
  })
})