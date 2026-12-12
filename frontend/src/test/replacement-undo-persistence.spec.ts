import { test, expect } from './fixtures'
import { createThread } from './helpers'
import {
  allowNoReplacementSnapshotYet,
  allowSessionlessRollBootstrap,
  authHeaders,
  confirmComicVineIssue,
  createReadingList,
  getFirstIssueId,
  getIssueReadState,
  getLastRating,
  getReadingList,
  getReadingSessions,
} from './cbl-replace-review.fixtures'

test.describe('Replacement Undo persistence', () => {
  test.beforeEach(({ allowExpectedBrowserFailures }) => {
    allowNoReplacementSnapshotYet(allowExpectedBrowserFailures)
    allowSessionlessRollBootstrap(allowExpectedBrowserFailures)
  })

  test('Undo survives leaving the Reading List editor and a full page reload', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const keepTitle = `Undo Keep ${suffix}`
    const removedTitle = `Undo Removed ${suffix}`
    const manualTitle = `Undo Manual ${suffix}`
    const listName = `Undo Persistence List ${suffix}`
    const keep = await createThread(page, {
      title: keepTitle,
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
    const keepIssueId = await getFirstIssueId(page, keep.id)
    const removedIssueId = await getFirstIssueId(page, removed.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)
    const headers = await authHeaders(page)

    const listId = await createReadingList(
      page,
      listName,
      'undo persistence across navigation and reload',
      [keepIssueId, removedIssueId, manualIssueId],
      'loose',
    )

    // The ingested fixture source (fixtures/cbl-mirror) names these issues by
    // ComicVine id; the real v2 catalog, preview, commit, snapshot and undo
    // all run against durable server state.
    await confirmComicVineIssue(page, keepIssueId, 99600601)
    await confirmComicVineIssue(page, removedIssueId, 99600602)

    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    const ordered = builder.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(ordered).toContainText(keepTitle)
    await expect(ordered).toContainText(removedTitle)
    await expect(ordered).toContainText(manualTitle)

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('E2E Replace Undo Persistence')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /E2E Replace Undo Persistence/ }).click()

    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toBeVisible()
    await review.getByTestId(`toggle-${removedIssueId}`).uncheck()
    await page.getByTestId('confirm-replace').click()

    await expect(ordered).toContainText(keepTitle)
    await expect(ordered).toContainText(manualTitle)
    await expect(ordered).not.toContainText(removedTitle)
    await expect(builder.getByRole('button', { name: 'Undo last save' })).toBeVisible()

    // Rate the kept issue AFTER the replacement commits, so the durable Undo
    // below runs against a post-commit rating and its read history.
    const rating = await page.request.patch(`/api/v2/issues/${keepIssueId}`, {
      headers,
      data: {
        status: 'read',
        rating: 4.5,
        idempotency_key: `test-undo-persistence-${keepIssueId}-${Date.now()}`,
        source: 'direct',
      },
    })
    expect(rating.ok(), await rating.text()).toBeTruthy()
    expect(await getLastRating(page, keep.id)).toBe(4.5)
    const sessionsBeforeUndo = await getReadingSessions(page)
    const readStateBeforeUndo = await getIssueReadState(page, keep.id, keepIssueId)
    expect(readStateBeforeUndo.status).toBe('read')
    expect(readStateBeforeUndo.read_at).not.toBeNull()

    // Leave the editor for the Reading Lists index, then open the same list again.
    await page.getByRole('link', { name: 'All Reading Lists' }).click()
    await expect(page).toHaveURL(/\/reading-lists\/?$/)
    await page.getByRole('link', { name: new RegExp(listName) }).click()
    await expect(page).toHaveURL(new RegExp(`/reading-lists/${listId}$`))
    await expect(builder.getByRole('button', { name: 'Undo last save' })).toBeVisible()

    // The editor remounts on reload; the Undo affordance must come back from
    // the durable server-side snapshot, not from in-memory client state.
    await page.reload({ waitUntil: 'domcontentloaded' })
    await expect(builder.getByRole('list', { name: 'Custom CBL ordered issues' })).toContainText(manualTitle)
    await expect(builder.getByRole('button', { name: 'Undo last save' })).toBeVisible()

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(builder.getByRole('status')).toContainText(
      'Read history and ratings were not changed',
    )
    await expect(builder.getByRole('list', { name: 'Custom CBL ordered issues' })).toContainText(
      removedTitle,
    )

    const restored = await getReadingList(page, listId)
    expect(restored.entries.map((entry) => entry.issue_id)).toEqual([
      keepIssueId,
      removedIssueId,
      manualIssueId,
    ])

    // The post-commit rating, its ReadingSession history, and the issue's
    // read state survived navigation, reload, and Undo unchanged.
    expect(await getLastRating(page, keep.id)).toBe(4.5)
    expect(await getReadingSessions(page)).toEqual(sessionsBeforeUndo)
    expect(await getIssueReadState(page, keep.id, keepIssueId)).toEqual(readStateBeforeUndo)
  })
})
