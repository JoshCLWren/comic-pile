/**
 * Issue #3466: Double-clicking "Create Series" creates two identical series
 *
 * Acceptance criteria:
 * - Create Series is disabled from first click until response arrives
 * - Server is idempotent for duplicate create requests
 * - Test double-clicks Create Series and asserts exactly one series is created
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import {
  gotoQueue,
  waitForQueueReady,
  dismissRollNudgeIfPresent,
  openTypedAddSeriesForm,
} from './helpers'

test.describe('Issue #3466: Create Series double-click prevention', () => {
  test('double-clicking Create Series creates only one series', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await gotoQueue(page)
    await waitForQueueReady(page)

    const uniqueTitle = `DoubleClick Test ${Date.now()}`
    await openTypedAddSeriesForm(page)
    await page.locator('#create-thread-title').fill(uniqueTitle)
    await expect(page.locator('#create-thread-format')).toHaveCount(0)
    await page.locator('#create-thread-issues').fill('1-3')

    const createButton = page.getByRole('button', { name: /create series/i })
    // Double click rapidly
    await createButton.dblclick()

    // Wait for creation to settle. Scope to the queue row: the dialog's
    // duplicate advisory also renders the typed title.
    const createdRow = page.getByTestId('queue-thread-item').filter({ hasText: uniqueTitle })
    await expect(createdRow).toBeVisible({ timeout: 15000 })

    // Assert exactly one instance appears in the queue
    await expect(createdRow).toHaveCount(1)

    await dismissRollNudgeIfPresent(page)
  })
})
