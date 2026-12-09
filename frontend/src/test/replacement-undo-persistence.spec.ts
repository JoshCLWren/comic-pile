/**
 * Issue #6439 Chromium acceptance: a committed CBL replacement must stay
 * undoable after the reader leaves the Reading List editor for the index and
 * after a full reload. Undo then restores membership without erasing a saved
 * rating. The Undo token is server state, so this spec deliberately does not
 * mock the replacement-snapshot or undo endpoints.
 */
import { test, expect } from './fixtures'
import type { Page } from '@playwright/test'
import { authHeaders, createThread } from './helpers'
import { offerThreadAsPending } from './pendingOffer'

const catalogPage = (items: unknown[]) => ({
  items,
  total: items.length,
  catalog_total: items.length,
})

type PreviewEntry = {
  cbl_position: number
  cbl_entry_id: number
  series_name: string
  issue_number: string
  series_group_id: string
  adoption_class: string
  adoption_decision: string
  adopted: boolean
  resolved_issue_id: number | null
  resolution_status: string
}

function previewBody(sourceListId: number, entries: PreviewEntry[]) {
  return {
    source: {
      source_list_id: sourceListId,
      source_repository: 'shared/cbls',
      source_path: `undo-persistence-${sourceListId}.cbl`,
      content_hash: `undo-persistence-hash-${sourceListId}`,
      revision_sha: `undo-persistence-revision-${sourceListId}`,
    },
    total_positions: entries.length,
    entries,
    summary: {
      reused_existing_count: entries.length,
      missing_would_create_count: 0,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: entries.length,
      final_adopted_order: entries.map((entry) => entry.cbl_position),
      reused_existing_positions: entries.map((entry) => entry.cbl_position),
      missing_would_create_positions: [],
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
    },
  }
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
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const keepTitle = `Undo Persist Keep ${suffix}`
    const removedTitle = `Undo Persist Removed ${suffix}`
    const manualTitle = `Undo Persist Manual ${suffix}`
    const listName = `Undo Persist List ${suffix}`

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
    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    const ordered = builder.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(ordered).toContainText(manualTitle)

    const sourceId = 9601
    const entries: PreviewEntry[] = [
      {
        cbl_position: 0,
        cbl_entry_id: 1,
        series_name: keepTitle,
        issue_number: '1',
        series_group_id: `undo-keep-${suffix}`,
        adoption_class: 'existing',
        adoption_decision: 'included_existing',
        adopted: true,
        resolved_issue_id: keepIssueId,
        resolution_status: 'resolved_exact',
      },
      {
        cbl_position: 1,
        cbl_entry_id: 2,
        series_name: removedTitle,
        issue_number: '1',
        series_group_id: `undo-removed-${suffix}`,
        adoption_class: 'existing',
        adoption_decision: 'included_existing',
        adopted: true,
        resolved_issue_id: removedIssueId,
        resolution_status: 'resolved_exact',
      },
    ]
    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: sourceId,
            name: 'Undo Persistence Source',
            source_path: `undo-persistence-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: entries.length,
            content_hash: 'undo-persistence-hash',
            revision_sha: 'undo-persistence-revision',
          },
        ]),
      }),
    )
    await page.route(`**/api/v1/issue-identity/cbl/${sourceId}/adoption-preview`, (route) =>
      route.fulfill({ json: previewBody(sourceId, entries) }),
    )

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Undo Persistence')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Undo Persistence Source/ }).click()

    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toBeVisible()
    await review.getByTestId(`toggle-${removedIssueId}`).uncheck()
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
