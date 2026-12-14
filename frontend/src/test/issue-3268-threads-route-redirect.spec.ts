/** #3268: canonical thread navigation and legacy thread bookmarks. */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread } from './helpers'
import { createReadingList, getFirstIssueId } from './cbl-replace-review.fixtures'

const THREAD_TITLE = 'Redirect Target Series'
async function seedThread(page: Page): Promise<number> {
  const thread = await createThread(page, { title: THREAD_TITLE, issues_remaining: 1, total_issues: 1 })
  return thread.id
}

test.describe('Issue #3268: thread detail navigation', () => {
  test('hard navigation to a legacy /threads/:id URL redirects to the working thread page', async ({ authenticatedPage: page }) => {
    const threadId = await seedThread(page)
    await page.goto(`/threads/${threadId}`, { waitUntil: 'domcontentloaded' })
    await expect(page).toHaveURL(new RegExp(`/thread/${threadId}$`))
    await expect(page.getByRole('heading', { name: THREAD_TITLE })).toBeVisible()
  })
  test('canonical Reading List member in Queue opens the working thread page', async ({ authenticatedPage: page }) => {
    const threadId = await seedThread(page)
    const issueId = await getFirstIssueId(page, threadId)
    await createReadingList(page, 'Redirect QA List', 'Canonical navigation', [issueId])
    await page.goto('/queue')
    await page.getByRole('heading', { name: THREAD_TITLE }).click()
    await expect(page).toHaveURL(new RegExp(`/thread/${threadId}$`))
    await expect(page.getByRole('heading', { name: THREAD_TITLE })).toBeVisible()
  })
})
