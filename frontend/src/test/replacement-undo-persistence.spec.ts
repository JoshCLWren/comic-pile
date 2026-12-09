/**
 * Issue #6439 Chromium acceptance: a committed CBL replacement must stay
 * undoable after the reader leaves the Reading List editor for the index and
 * after a full reload. Undo then restores membership without erasing a saved
 * rating.
 *
 * The replacement, durable Undo token, and Undo write all go through the real
 * native v2 API. The shared CBL catalog is empty in a disposable test database,
 * so this spec inserts one source list whose entries resolve to the threads the
 * test just created. Nothing is mocked at the HTTP boundary.
 */
import { execFileSync } from 'node:child_process'
import { test, expect } from './fixtures'
import type { Page } from '@playwright/test'
import { authHeaders, createThread } from './helpers'
import { dropSavedEntryAndConfirm, offerThreadAsPending } from './pendingOffer'

/** Quote one string literal for the disposable test database. */
function sqlLiteral(value: string): string {
  return `'${value.replaceAll("'", "''")}'`
}

/**
 * Insert a shared CBL source list for this run. Both entries resolve to the
 * reader's owned issues through the title/number fallback, so the real
 * replacement preview and commit can run against a fresh database.
 */
function seedCblSource(
  sourceId: number,
  listId: number,
  firstEntryId: number,
  sourceName: string,
  suffix: number,
  keepTitle: string,
  removedTitle: string,
): void {
  const databaseUrl = process.env.RUST_ROLL_DATABASE_URL ?? process.env.E2E_TEST_DB_URL
  if (!databaseUrl) {
    throw new Error(
      'Replacement Undo persistence needs RUST_ROLL_DATABASE_URL or E2E_TEST_DB_URL for its disposable catalog fixture.',
    )
  }
  const sql = `
    INSERT INTO cbl_sources (id, repository, revision_sha, synced_at, created_at, updated_at)
    VALUES (${sourceId}, ${sqlLiteral(`e2e/undo-persistence-${suffix}`)}, ${sqlLiteral(`rev-${suffix}`)}, NOW(), NOW(), NOW());
    INSERT INTO cbl_source_lists
      (id, source_id, source_path, name, declared_issue_count, content_hash,
       revision_sha, active, created_at, updated_at)
    VALUES (${listId}, ${sourceId}, ${sqlLiteral(`E2E/Undo-Persistence-${suffix}.cbl`)},
            ${sqlLiteral(sourceName)}, 2, ${sqlLiteral(`hash-${suffix}`)},
            ${sqlLiteral(`rev-${suffix}`)}, TRUE, NOW(), NOW());
    INSERT INTO cbl_source_entries
      (id, list_id, "position", series_name, issue_number, volume_year,
       publication_year, external_series_identity_id, external_issue_identity_id, created_at)
    VALUES
      (${firstEntryId}, ${listId}, 0, ${sqlLiteral(keepTitle)}, '1', NULL, NULL, NULL, NULL, NOW()),
      (${firstEntryId + 1}, ${listId}, 1, ${sqlLiteral(removedTitle)}, '1', NULL, NULL, NULL, NULL, NOW());
  `
  execFileSync('psql', [databaseUrl, '-v', 'ON_ERROR_STOP=1', '-c', sql], {
    stdio: 'pipe',
  })
}

async function getFirstIssueId(page: Page, threadId: number): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the issues[].id field from the response body
  const data = await response.json() as { issues: Array<{ id: number }> }
  expect(data.issues.length).toBeGreaterThan(0)
  return data.issues[0].id
}

type ReadingListResponse = {
  id: number
  entries: Array<{ issue_id: number; position: number }>
}

async function createReadingList(
  page: Page,
  name: string,
  issueIds: number[],
): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.post('/api/v2/reading-lists', {
    headers,
    data: {
      name,
      description: 'replacement Undo persistence',
      mode: 'loose',
      issue_ids: issueIds,
      entry_intents: Object.fromEntries(
        issueIds.map((issueId) => [issueId, { gate: 'none', skipped: false }]),
      ),
      checkpoint_issue_ids: [],
    },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the created Reading List id from the body
  const created = await response.json() as { id: number }
  return created.id
}

async function getReadingList(page: Page, listId: number): Promise<ReadingListResponse> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only id and entries[].issue_id from the response body
  return await response.json() as ReadingListResponse
}

test.describe('Replacement Undo persistence', () => {
  test('keeps Undo across index navigation and reload, then restores membership and rating', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    // An ordinary "nothing to undo" lookup answers 404 before the replacement
    // commits, and again after Undo clears the token.
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'status of 404 (Not Found)' },
      {
        category: 'console',
        message: 'replacement-snapshots/latest AxiosError: Request failed with status code 404',
      },
    )
    const page = authenticatedPage
    const suffix = Date.now()
    const keepTitle = `Undo Persist Keep ${suffix}`
    const removedTitle = `Undo Persist Removed ${suffix}`
    const manualTitle = `Undo Persist Manual ${suffix}`
    const listName = `Undo Persist List ${suffix}`
    const sourceName = `Undo Persistence Source ${suffix}`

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

    // A saved rating must survive the replacement and its Undo unchanged.
    const headers = await authHeaders(page)
    await offerThreadAsPending(page, keep.id)
    const rating = await page.request.patch(`/api/v2/issues/${keepIssueId}`, {
      headers,
      data: {
        status: 'read',
        rating: 4.5,
        idempotency_key: `undo-persist-${keepIssueId}-${Date.now()}`,
        source: 'direct',
      },
    })
    expect(rating.ok(), await rating.text()).toBeTruthy()
    const ratedThread = await page.request.get(`/api/v2/threads/${keep.id}`, { headers })
    expect(ratedThread.ok(), await ratedThread.text()).toBeTruthy()
    // SAFETY: the test reads only last_rating from the thread detail
    expect(((await ratedThread.json()) as { last_rating: number | null }).last_rating).toBe(4.5)

    const listId = await createReadingList(page, listName, [
      keepIssueId,
      removedIssueId,
      manualIssueId,
    ])

    const sourceId = 1_000_000_000 + (suffix % 1_000_000_000)
    seedCblSource(
      sourceId,
      sourceId + 1,
      sourceId + 2,
      sourceName,
      suffix,
      keepTitle,
      removedTitle,
    )

    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    const ordered = builder.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(ordered).toContainText(manualTitle)

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill(sourceName)
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: new RegExp(sourceName) }).click()

    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toBeVisible()
    await dropSavedEntryAndConfirm(page, removedIssueId)
    await review.getByRole('button', { name: 'Confirm replacement of this list' }).click()

    await expect(ordered).toContainText(keepTitle)
    await expect(ordered).toContainText(manualTitle)
    await expect(ordered).not.toContainText(removedTitle)
    await expect(builder.getByRole('button', { name: 'Undo last save' })).toBeVisible()

    // Leave the editor for the Reading Lists index and reopen the same list.
    await page.getByRole('link', { name: 'All Reading Lists' }).click()
    await expect(page).toHaveURL(/\/reading-lists$/)
    await page.getByRole('link', { name: new RegExp(listName) }).click()
    await expect(page).toHaveURL(new RegExp(`/reading-lists/${listId}$`))

    const returnedBuilder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await expect(
      returnedBuilder.getByRole('button', { name: 'Undo last save' }),
    ).toBeVisible()

    // Reload the editor: the affordance must come from the durable server token.
    await page.reload({ waitUntil: 'domcontentloaded' })
    const reloadedBuilder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    const reloadedOrdered = reloadedBuilder.getByRole('list', { name: 'Custom CBL ordered issues' })
    const reloadedUndo = reloadedBuilder.getByRole('button', { name: 'Undo last save' })
    await expect(reloadedUndo).toBeVisible()
    await expect(reloadedOrdered).not.toContainText(removedTitle)

    await reloadedUndo.click()
    await expect(reloadedBuilder.getByRole('status')).toContainText(
      'Read history and ratings were not changed',
    )
    await expect(reloadedOrdered).toContainText(removedTitle)

    const restored = await getReadingList(page, listId)
    expect(restored.entries.map((entry) => entry.issue_id)).toEqual([
      keepIssueId,
      removedIssueId,
      manualIssueId,
    ])

    const threadAfterUndo = await page.request.get(`/api/v2/threads/${keep.id}`, { headers })
    expect(threadAfterUndo.ok(), await threadAfterUndo.text()).toBeTruthy()
    // SAFETY: the test reads only last_rating from the thread detail
    expect(((await threadAfterUndo.json()) as { last_rating: number | null }).last_rating).toBe(4.5)
  })
})
