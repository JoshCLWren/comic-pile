/**
 * Issue #3709: bulk tagging must clear a successful selection, keep a failed
 * selection available for retry, and never resurrect a stale selection after
 * navigation.
 *
 * Auth, thread creation, tag creation and the real bulk-assignment endpoint are
 * exercised. Only the first failure attempt is intercepted so the retry proves
 * the same selection reaches a genuine save.
 *
 * Inventory ID: THREAD-003
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { authHeaders, createThread } from './helpers'

type CreatedTag = { tag: { id: number } }

async function createBulkTag(page: Parameters<typeof authHeaders>[0], name: string) {
  const headers = await authHeaders(page)
  const response = await page.request.post('/api/v2/tags', {
    headers,
    data: { name, color: 'red', scope: 'private' },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the create endpoint returned its canonical tag envelope; only the validated id is read here.
  return (await response.json() as CreatedTag).tag.id
}

async function selectTwoIssues(page: Parameters<typeof authHeaders>[0], threadTitle: string) {
  await page.goto(`/thread/${(await createThread(page, { title: threadTitle, issues_remaining: 2, total_issues: 2 })).id}`)
  await page.getByRole('button', { name: 'Expand', exact: true }).click()
  await expect(page.getByRole('group', { name: `Issue #1 in ${threadTitle}` })).toBeVisible()
  await page.getByRole('button', { name: 'Select', exact: true }).click()
  await page.getByRole('checkbox', { name: 'Select issue #1' }).check()
  await page.getByRole('checkbox', { name: 'Select issue #2' }).check()
}

test('successful bulk tag clears the selection and keeps SELECT actionable', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const threadTitle = `Bulk success ${suffix}`
  const tagName = `Bulk tag ${suffix}`
  await createBulkTag(page, tagName)

  await selectTwoIssues(page, threadTitle)
  await page.getByRole('button', { name: tagName, exact: true }).click()
  await page.getByRole('button', { name: 'Add tag to 2', exact: true }).click()

  await expect(page.getByText(`Tagged “${tagName}” on 2 of 2 selected issues.`)).toBeVisible()
  await expect(page.getByRole('toolbar')).toHaveCount(0)
  await expect(page.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  await expect(page.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
  await expect(page.getByRole('button', { name: 'Done', exact: true })).toHaveAttribute('aria-pressed', 'true')

  // Leaving and re-entering SELECT mode starts from an empty selection.
  await page.getByRole('button', { name: 'Done', exact: true }).click()
  await page.getByRole('button', { name: 'Select', exact: true }).click()
  await expect(page.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  await expect(page.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
  await expect(page.getByRole('toolbar')).toHaveCount(0)
})

test('server-refused bulk tag keeps the error and selection for a successful retry', async ({ authenticatedPage: page, allowExpectedBrowserFailures }) => {
  // The first attempt is deliberately refused; its console diagnostics are the
  // expected transport noise this regression exercises.
  allowExpectedBrowserFailures.allow({ category: 'console', message: 'status of 403 (Forbidden)' })
  allowExpectedBrowserFailures.allow({ category: 'console', message: 'API Error: /v2/tags/' })
  const suffix = `${Date.now()}`
  const threadTitle = `Bulk retry ${suffix}`
  const tagName = `Bulk retry tag ${suffix}`
  const tagId = await createBulkTag(page, tagName)

  let attempts = 0
  await page.route(`**/api/v2/tags/${tagId}/assignment-batches`, async (route) => {
    if (route.request().method() !== 'POST') {
      await route.continue()
      return
    }
    attempts += 1
    if (attempts === 1) {
      await route.fulfill({
        status: 403,
        contentType: 'application/json',
        body: JSON.stringify({ detail: 'Tag is managed by an admin' }),
      })
      return
    }
    await route.continue()
  })

  await selectTwoIssues(page, threadTitle)
  await page.getByRole('button', { name: tagName, exact: true }).click()
  await page.getByRole('button', { name: 'Add tag to 2', exact: true }).click()

  await expect(page.getByRole('alert')).toHaveText('Tag is managed by an admin')
  await expect(page.getByRole('toolbar', { name: 'Bulk tag editing for 2 selected issues' })).toBeVisible()
  await expect(page.getByRole('checkbox', { name: 'Select issue #1' })).toBeChecked()
  await expect(page.getByRole('checkbox', { name: 'Select issue #2' })).toBeChecked()

  await page.getByRole('button', { name: 'Add tag to 2', exact: true }).click()

  await expect(page.getByText(`Tagged “${tagName}” on 2 of 2 selected issues.`)).toBeVisible()
  await expect(page.getByRole('toolbar')).toHaveCount(0)
  await expect(page.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  await expect(page.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
  expect(attempts).toBe(2)
})

test('navigating away and back does not resurrect a completed bulk selection', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const threadTitle = `Bulk navigation ${suffix}`
  const tagName = `Bulk nav tag ${suffix}`
  await createBulkTag(page, tagName)

  await selectTwoIssues(page, threadTitle)
  await page.getByRole('button', { name: tagName, exact: true }).click()
  await page.getByRole('button', { name: 'Add tag to 2', exact: true }).click()
  await expect(page.getByText(`Tagged “${tagName}” on 2 of 2 selected issues.`)).toBeVisible()

  const other = await createThread(page, {
    title: `Bulk navigation other ${suffix}`,
    issues_remaining: 1,
    total_issues: 1,
  })
  await page.goto(`/thread/${other.id}`)
  await expect(page.getByRole('heading', { name: `Bulk navigation other ${suffix}` })).toBeVisible()

  await page.goBack()
  await expect(page.getByRole('heading', { name: threadTitle })).toBeVisible()
  await page.getByRole('button', { name: 'Expand', exact: true }).click()
  await expect(page.getByRole('group', { name: `Issue #1 in ${threadTitle}` })).toBeVisible()
  await page.getByRole('button', { name: 'Select', exact: true }).click()
  await expect(page.getByRole('checkbox', { name: 'Select issue #1' })).not.toBeChecked()
  await expect(page.getByRole('checkbox', { name: 'Select issue #2' })).not.toBeChecked()
  await expect(page.getByRole('toolbar')).toHaveCount(0)
})
