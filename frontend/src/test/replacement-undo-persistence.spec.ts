import { test, expect } from './fixtures'
import type { Page } from '@playwright/test'
import { createThread, getAuthToken } from './helpers'
const catalogPage = (items: unknown[]) => ({ items, total: items.length, catalog_total: items.length })

async function getCsrf(page: Page, token: string | null): Promise<string> {
  const response = await page.request.get('/api/v2/auth/csrf', {
    headers: token ? { Authorization: `Bearer ${token}` } : undefined,
  })
  expect(response.ok()).toBeTruthy()
  // SAFETY: the test reads only csrf_token from the response body
  const data = await response.json() as { csrf_token?: string }
  expect(data.csrf_token).toBeDefined()
  return data.csrf_token!
}

async function authHeaders(page: Page) {
  const token = await getAuthToken(page)
  expect(token).toBeTruthy()
  const csrf = await getCsrf(page, token)
  return {
    'Content-Type': 'application/json',
    'X-CSRF-Token': csrf,
    Authorization: `Bearer ${token}`,
  }
}

async function getFirstIssueId(page: Page, threadId: number): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  const data = await response.json() as { issues: Array<{ id: number }> }
  expect(data.issues.length).toBeGreaterThan(0)
  return data.issues[0].id
}

type ReadingListResponse = {
  id: number
  name: string
  description: string | null
  mode: string
  updated_at: string
  entries: Array<{ issue_id: number; position: number }>
}

async function createReadingList(
  page: Page,
  name: string,
  description: string,
  issueIds: number[],
  mode: 'strict' | 'loose' = 'loose',
): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.post('/api/v2/reading-lists', {
    headers,
    data: {
      name,
      description,
      mode,
      issue_ids: issueIds,
      entry_intents: Object.fromEntries(
        issueIds.map((issueId) => [issueId, { gate: 'none', skipped: false }]),
      ),
      checkpoint_issue_ids: [],
    },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  const created = (await response.json()) as { id: number }
  return created.id
}

async function getReadingList(page: Page, listId: number): Promise<ReadingListResponse> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the response fields listed in this type
  return (await response.json()) as ReadingListResponse
}

type PreviewEntry = {
  cbl_position: number
  cbl_entry_id: number
  series_name: string
  issue_number: string
  series_group_id: string
  adoption_class: string
  adoption_decision: string
  adopted: boolean
  resolved_issue_id: number
  resolution_status: string
}

const previewBody = (sourceId: number, entries: PreviewEntry[]) => ({
  source: {
    source_list_id: sourceId,
    source_repository: 'shared/cbls',
    source_path: `persistence-${sourceId}.cbl`,
    content_hash: `persistence-${sourceId}-hash`,
    revision_sha: `persistence-${sourceId}-revision`,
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
    final_adopted_order: entries.map((_, index) => index),
    reused_existing_positions: entries.map((_, index) => index),
    missing_would_create_positions: [],
    excluded_positions: [],
    unresolved_positions: [],
    awaiting_opt_in_positions: [],
  },
})

test.describe('Replacement Undo persistence', () => {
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

    // Save a rating on the kept issue so undo must prove it does not erase it.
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

    const listId = await createReadingList(
      page,
      listName,
      'undo persistence across navigation and reload',
      [keepIssueId, removedIssueId, manualIssueId],
      'loose',
    )

    // Only the external CBL catalog and adoption preview are stubbed; the
    // replacement commit, the undo snapshot and the undo itself all hit the
    // real backend so the affordance is proven against durable server state.
    const entries: PreviewEntry[] = [
      {
        cbl_position: 0,
        cbl_entry_id: 1,
        series_name: keepTitle,
        issue_number: '1',
        series_group_id: `keep-${suffix}`,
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
        series_group_id: `removed-${suffix}`,
        adoption_class: 'existing',
        adoption_decision: 'included_existing',
        adopted: true,
        resolved_issue_id: removedIssueId,
        resolution_status: 'resolved_exact',
      },
    ]
    const sourceId = 9401
    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: sourceId,
            name: 'Undo Persistence Source',
            source_path: `undo-persistence-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 2,
            content_hash: `undo-persistence-${suffix}-hash`,
            revision_sha: `undo-persistence-${suffix}-revision`,
          },
        ]),
      }),
    )
    await page.route(`**/api/v1/issue-identity/cbl/${sourceId}/adoption-preview`, (route) =>
      route.fulfill({
        json: previewBody(sourceId, entries),
      }),
    )

    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    const ordered = builder.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(ordered).toContainText(keepTitle)
    await expect(ordered).toContainText(removedTitle)
    await expect(ordered).toContainText(manualTitle)

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Undo Persistence')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Undo Persistence Source/ }).click()

    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toBeVisible()
    await review.getByTestId(`toggle-${removedIssueId}`).uncheck()
    await page.getByTestId('confirm-replace').click()

    await expect(ordered).toContainText(keepTitle)
    await expect(ordered).toContainText(manualTitle)
    await expect(ordered).not.toContainText(removedTitle)
    await expect(builder.getByRole('button', { name: 'Undo last save' })).toBeVisible()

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

    const threadAfterUndo = await page.request.get(`/api/v2/threads/${keep.id}`, { headers })
    expect(threadAfterUndo.ok(), await threadAfterUndo.text()).toBeTruthy()
    // SAFETY: the test reads only last_rating from the thread detail
    expect(((await threadAfterUndo.json()) as { last_rating: number | null }).last_rating).toBe(4.5)
  })
})
