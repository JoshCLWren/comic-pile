/**
 * #7726 browser audit: a stopped series resumes and restores at the front.
 *
 * At 390x700 and 1440x900, against the real app and API:
 * - the series page of a stopped series shows "Resume reading" and no
 *   "Stop reading";
 * - tapping Resume reading shows a toast, puts the series at Queue position 1
 *   and in Roll Candidates;
 * - the Queue header shows "Removed (n)" from the active Queue response,
 *   hides it at 0, and opens the removed list in one tap without loading it
 *   on Queue open;
 * - "Restore to Queue" from that list shows a toast and puts the series at
 *   Queue position 1 and in Roll Candidates.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { createThread, waitForQueueReady } from './helpers'
import { authHeaders } from './harness/auth'

const VIEWPORTS = [
  { name: 'phone-390x700', width: 390, height: 700 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

async function stopSeries(page: Page, threadId: number): Promise<void> {
  const headers = await authHeaders(page)
  const response = await page.request.post('/api/v2/queue-exclusions:stopReadingSeries', {
    headers,
    data: { thread_id: threadId },
  })
  expect(response.ok(), await response.text()).toBe(true)
}

async function expectFirstInQueue(page: Page, title: string): Promise<void> {
  const card = page.locator('[data-testid="queue-thread-item"]').filter({ hasText: title })
  await expect(card).toBeVisible()
  await expect(card).toContainText('#1')
}

async function expectInRollCandidates(page: Page, title: string): Promise<void> {
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const candidates = page.getByTestId('roll-candidates-trigger')
  await expect(candidates).toBeVisible({ timeout: 15000 })
  await expect(candidates).toBeEnabled()
  await candidates.click()
  const dialog = page.getByTestId('roll-candidates-dialog')
  await expect(dialog).toBeVisible()
  await expect(dialog.getByText(title, { exact: true }).first()).toBeVisible()
}

for (const viewport of VIEWPORTS) {
  test(`#7726 stopped series resumes and restores at the front at ${viewport.name}`, async ({ authenticatedPage: page }) => {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })

    const east = await createThread(page, {
      title: 'East of West',
      issues_remaining: 1,
      total_issues: 1,
    })
    const paper = await createThread(page, {
      title: 'Paper Girls',
      issues_remaining: 1,
      total_issues: 1,
    })

    // 1. A stopped series page offers Resume reading, never Stop reading.
    await stopSeries(page, east.id)
    await page.goto(`/thread/${east.id}`, { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('heading', { name: 'East of West' })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Resume reading East of West' })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Stop reading East of West' })).toHaveCount(0)

    // 2. Tapping Resume reading shows a toast and lands at Queue #1 and in Candidates.
    await page.getByRole('button', { name: 'Resume reading East of West' }).click()
    await expect(page.getByTestId('toast-notification')).toContainText(
      'Resumed "East of West" at the top of the queue.',
    )
    await expect(page.getByRole('button', { name: 'Stop reading East of West' })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Resume reading East of West' })).toHaveCount(0)

    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)
    await expectFirstInQueue(page, 'East of West')
    // Nothing is removed yet, so the More menu keeps the Removed entry hidden.
    await page.getByRole('button', { name: 'More' }).click()
    await expect(page.getByRole('menuitem', { name: /Removed/ })).toHaveCount(0)
    await page.keyboard.press('Escape')
    await expectInRollCandidates(page, 'East of West')

    // 3. The Queue More menu's Removed entry loads and opens the removed list in one tap.
    await stopSeries(page, paper.id)
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await waitForQueueReady(page)
    await page.getByRole('button', { name: 'More' }).click()
    const removedJump = page.getByRole('menuitem', { name: 'Removed (1)' })
    await expect(removedJump).toBeVisible()
    await removedJump.click()
    const restore = page.getByRole('button', { name: 'Restore Paper Girls to queue' })
    await expect(restore).toBeVisible()

    // 4. Restore to Queue behaves the same: toast, Queue #1 and Candidates.
    await restore.click()
    await expect(page.getByTestId('toast-notification')).toContainText(
      'Restored "Paper Girls" at the top of the queue.',
    )
    await expectFirstInQueue(page, 'Paper Girls')
    await expectInRollCandidates(page, 'Paper Girls')
  })
}
