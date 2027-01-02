/**
 * #7112 A6: real-API Chromium resilience coverage for replacement review.
 * Preview and commit failures are injected once through the browser transport
 * so the real recovery, choice preservation and retry behavior run end-to-end.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { createThread, startRequestLedger } from './helpers'
import {
  allowNoReplacementSnapshotYet,
  confirmComicVineIssue,
  createReadingList,
  getFirstIssueId,
  getReadingList,
} from './cbl-replace-review.fixtures'

async function prepareReplacementFixture(page: Page) {
  const suffix = globalThis.crypto.randomUUID().slice(0, 8)
  const keptTitle = `Resilience Kept ${suffix}`
  const removedTitle = `Resilience Removed ${suffix}`
  const manualTitle = `Resilience Manual ${suffix}`
  const kept = await createThread(page, {
    title: keptTitle,
    issues_remaining: 1,
    total_issues: 1,
  })
  const removed = await createThread(page, {
    title: removedTitle,
    issues_remaining: 1,
    total_issues: 1,
  })
  const manual = await createThread(page, {
    title: manualTitle,
    issues_remaining: 1,
    total_issues: 1,
  })
  const keptIssueId = await getFirstIssueId(page, kept.id)
  const removedIssueId = await getFirstIssueId(page, removed.id)
  const manualIssueId = await getFirstIssueId(page, manual.id)
  return { suffix, keptTitle, removedTitle, manualTitle, keptIssueId, removedIssueId, manualIssueId }
}

async function openReplacementReview(page: Page, listName: string): Promise<void> {
  const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
  await expect(builder).toBeVisible()
  await builder.getByRole('button', { name: 'Replace using a shared reading list' }).click()
  await page.getByLabel('Search shared reading lists').fill('E2E Replace Review Basic')
  await page.getByRole('button', { name: 'Find reading lists' }).click()
}

test.describe('CBL replacement review resilience (#7112)', () => {
  test.beforeEach(({ allowExpectedBrowserFailures }) => {
    allowNoReplacementSnapshotYet(allowExpectedBrowserFailures)
  })

  test('preview failure explains itself and Retry preview loads the real review without writing', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    allowExpectedBrowserFailures.allow({ category: 'console', message: '503' })
    const fixture = await prepareReplacementFixture(page)
    const listName = `Preview Retry List ${fixture.suffix}`
    const listId = await createReadingList(
      page,
      listName,
      'preview retry target',
      [fixture.keptIssueId, fixture.removedIssueId, fixture.manualIssueId],
    )
    await confirmComicVineIssue(page, fixture.keptIssueId, 99600101)
    await confirmComicVineIssue(page, fixture.removedIssueId, 99600102)

    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const ledger = startRequestLedger(page)
    await openReplacementReview(page, listName)

    let previewAttempts = 0
    let previewDown = true
    const previewPattern = new RegExp(`/api/v2/reading-lists/${listId}/replacements:preview$`)
    await page.route(previewPattern, async (route) => {
      if (route.request().method() !== 'POST') {
        await route.continue()
        return
      }
      previewAttempts += 1
      // Stays down through the automatic retries, so only Retry can recover.
      if (previewDown) {
        await route.fulfill({
          status: 503,
          json: { detail: 'Preview temporarily unavailable' },
        })
        return
      }
      await route.continue()
    })

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await page.getByRole('button', { name: /E2E Replace Review Basic/ }).click()
    await expect(builder.getByText('Preview temporarily unavailable')).toBeVisible()
    const failedAttempts = previewAttempts
    await expect(page.getByTestId('cbl-replace-review')).toHaveCount(0)
    await expect(page.getByLabel('Search shared reading lists')).toHaveValue('E2E Replace Review Basic')

    previewDown = false
    await builder.getByRole('button', { name: 'Retry preview' }).click()
    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toBeVisible()
    await expect.poll(() => previewAttempts).toBe(failedAttempts + 1)
    await expect(review.getByTestId(`before-${fixture.keptIssueId}`)).toContainText(fixture.keptTitle)
    // The after column names the issue as the shared list does, not as the reader's series does.
    await expect(review.getByTestId(`after-${fixture.removedIssueId}`)).toContainText('E2E Basic Removed #1')
    await expect(review.getByTestId(`manual-${fixture.manualIssueId}`)).toBeVisible()

    expect(ledger.count('POST', `/api/v2/reading-lists/${listId}/replacements`)).toBe(0)
    const unchanged = await getReadingList(page, listId)
    expect(unchanged.entries.map((entry) => entry.issue_id)).toEqual([
      fixture.keptIssueId,
      fixture.removedIssueId,
      fixture.manualIssueId,
    ])
  })

  test('failed commit preserves reviewed choices and retry sends the same payload once', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    allowExpectedBrowserFailures.allow({ category: 'console', message: '503' })
    await page.setViewportSize({ width: 390, height: 844 })
    const fixture = await prepareReplacementFixture(page)
    const listName = `Commit Retry List ${fixture.suffix}`
    const listId = await createReadingList(
      page,
      listName,
      'commit retry target',
      [fixture.keptIssueId, fixture.removedIssueId, fixture.manualIssueId],
    )
    await confirmComicVineIssue(page, fixture.keptIssueId, 99600101)
    await confirmComicVineIssue(page, fixture.removedIssueId, 99600102)

    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    await openReplacementReview(page, listName)
    await page.getByRole('button', { name: /E2E Replace Review Basic/ }).click()

    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toBeVisible()
    const keptToggle = review.getByTestId(`toggle-${fixture.keptIssueId}`)
    const removedToggle = review.getByTestId(`toggle-${fixture.removedIssueId}`)
    const manualToggle = review.getByTestId(`toggle-${fixture.manualIssueId}`)
    await expect(keptToggle).toBeChecked()
    await expect(removedToggle).toBeChecked()
    await expect(manualToggle).toBeChecked()
    await removedToggle.uncheck()
    await expect(removedToggle).not.toBeChecked()

    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    const confirmButton = review.getByTestId('confirm-replace')
    await confirmButton.scrollIntoViewIfNeeded()
    const confirmBox = await confirmButton.boundingBox()
    expect(confirmBox).not.toBeNull()
    expect(confirmBox!.height).toBeGreaterThanOrEqual(40)
    expect(confirmBox!.x).toBeGreaterThanOrEqual(0)
    expect(confirmBox!.x + confirmBox!.width).toBeLessThanOrEqual(391)

    let attempts = 0
    const bodies: string[] = []
    let releaseSecondAttempt: () => void = () => undefined
    const secondAttemptHeld = new Promise<void>((resolve) => {
      releaseSecondAttempt = resolve
    })
    const commitPattern = new RegExp(`/api/v2/reading-lists/${listId}/replacements$`)
    await page.route(commitPattern, async (route) => {
      if (route.request().method() !== 'POST') {
        await route.continue()
        return
      }
      attempts += 1
      bodies.push(route.request().postData() ?? '')
      if (attempts === 1) {
        await route.fulfill({
          status: 503,
          json: { detail: 'Replacement temporarily unavailable' },
        })
        return
      }
      if (attempts === 2) await secondAttemptHeld
      await route.continue()
    })

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await confirmButton.click()
    await expect(builder.getByText('Replacement temporarily unavailable')).toBeVisible()
    expect(attempts).toBe(1)
    await expect(review).toBeVisible()
    await expect(keptToggle).toBeChecked()
    await expect(removedToggle).not.toBeChecked()
    await expect(manualToggle).toBeChecked()
    const unchanged = await getReadingList(page, listId)
    expect(unchanged.entries.map((entry) => entry.issue_id)).toEqual([
      fixture.keptIssueId,
      fixture.removedIssueId,
      fixture.manualIssueId,
    ])

    // Retry the same reviewed choice set: while in flight the review stays
    // locked and keeps the reader's choices visible, then commits once.
    await confirmButton.click()
    await expect.poll(() => attempts).toBe(2)
    await expect(builder.getByRole('button', { name: 'Close replacement review' })).toBeDisabled()
    await expect(page.getByLabel('Search shared reading lists')).toBeDisabled()
    await expect(review).toBeVisible()
    await expect(keptToggle).toBeChecked()
    await expect(removedToggle).not.toBeChecked()
    await expect(manualToggle).toBeChecked()

    releaseSecondAttempt()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    await expect(page.getByTestId('cbl-replace-review')).toHaveCount(0)
    expect(attempts).toBe(2)
    expect(bodies).toHaveLength(2)
    expect(bodies[1]).toBe(bodies[0])
    // SAFETY: the test reads only the reviewed commit fields listed in this type.
    const commitBody = JSON.parse(bodies[0] ?? '{}') as {
      issue_ids: number[]
      entry_decisions: Record<string, boolean>
      confirm_manual_removals: boolean
    }
    expect([...commitBody.issue_ids].sort((a, b) => a - b)).toEqual(
      [fixture.keptIssueId, fixture.manualIssueId].sort((a, b) => a - b),
    )
    expect(commitBody.issue_ids).not.toContain(fixture.removedIssueId)
    expect(commitBody.confirm_manual_removals).toBe(false)
    expect(Object.values(commitBody.entry_decisions).some((value) => value === false)).toBe(true)

    const replaced = await getReadingList(page, listId)
    expect(replaced.entries.map((entry) => entry.issue_id).sort((a, b) => a - b)).toEqual(
      [fixture.keptIssueId, fixture.manualIssueId].sort((a, b) => a - b),
    )
    const ordered = builder.getByRole('list', { name: 'Custom list ordered issues' })
    await expect(ordered).toContainText(fixture.keptTitle)
    await expect(ordered).toContainText(fixture.manualTitle)
    await expect(ordered).not.toContainText(fixture.removedTitle)
  })
})
