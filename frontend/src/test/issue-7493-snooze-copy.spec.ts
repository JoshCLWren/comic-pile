import { expect } from '@playwright/test'
import { test } from './fixtures'
import {
  createThread,
  dismissRollNudgeIfPresent,
  gotoRollPage,
  waitForRollPageReady,
} from './helpers'

const viewports = [
  { width: 390, height: 844 },
  { width: 1440, height: 900 },
]

for (const viewport of viewports) {
  test(`Roll tells readers what snooze does at ${viewport.width}px (#7493)`, async ({
    authenticatedPage: page,
  }) => {
    await page.setViewportSize(viewport)
    await createThread(page, { title: 'Snooze Copy Alpha', issues_remaining: 2, total_issues: 2 })
    await createThread(page, { title: 'Snooze Copy Beta', issues_remaining: 2, total_issues: 2 })
    await gotoRollPage(page)
    await waitForRollPageReady(page)
    await dismissRollNudgeIfPresent(page)
    await page.getByTestId('main-die-3d').click()

    const button = page.getByRole('button', { name: 'Snooze & roll again', exact: true })
    await expect(button).toBeVisible({ timeout: 20000 })
    const explanation = 'This series stays out of rolls until tomorrow.'
    await expect(button).toHaveAccessibleDescription(explanation)
    // Frame the action and its explanation together in recorded evidence.
    const note = page.getByText(explanation, { exact: true })
    await note.scrollIntoViewIfNeeded()
    await expect(button).toBeInViewport({ ratio: 1 })
    await expect(note).toBeInViewport({ ratio: 1 })
  })
}
