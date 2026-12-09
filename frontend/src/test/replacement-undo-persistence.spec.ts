import { test, expect } from './fixtures'
import type { Page } from '@playwright/test'
import { authHeaders, createThread } from './helpers'
import { dropSavedEntryAndConfirm, offerThreadAsPending } from './pendingOffer'

const catalogPage = (items: unknown[]) => ({ items, total: items.length, catalog_total: items.length })

async function getFirstIssueId(page: Page, threadId: number): Promise<number> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}/issues`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the issue ids listed in this type
  const data = await response.json() as { issues: Array<{ id: number }> }
  expect(data.issues.length).toBeGreaterThan(0)
  return data.issues[0].id
}

async function createReadingPlan(page: Page, name: string): Promise<number> {
  await page.goto('/continuity-plans', { waitUntil: 'domcontentloaded' })
  await page.getByRole('button', { name: 'New Reading Plan' }).click()
  await expect(page.getByRole('heading', { name: 'New Reading Plan' })).toBeVisible()
  await page.getByLabel('Plan name').fill(name)
  await page.getByRole('radio', { name: /^Strict/i }).check()
  await page.getByRole('button', { name: 'Save plan' }).click()
  await expect(page).toHaveURL(/\/continuity-plans\/\d+/)
  return Number(page.url().match(/\/continuity-plans\/(\d+)/)?.[1])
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
      description: 'replacement undo persists across navigation and reload',
      mode: 'loose',
      issue_ids: issueIds,
      entry_intents: Object.fromEntries(
        issueIds.map((issueId) => [issueId, { gate: 'none', skipped: false }]),
      ),
      checkpoint_issue_ids: [],
    },
  })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the created list id from the response body
  const created = (await response.json()) as { id: number }
  return created.id
}

async function getReadingListIssueIds(page: Page, listId: number): Promise<number[]> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/reading-lists/${listId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only the entry issue ids from the response body
  const list = (await response.json()) as { entries: Array<{ issue_id: number }> }
  return list.entries.map((entry) => entry.issue_id)
}

async function getLastRating(page: Page, threadId: number): Promise<number | null> {
  const headers = await authHeaders(page)
  const response = await page.request.get(`/api/v2/threads/${threadId}`, { headers })
  expect(response.ok(), await response.text()).toBeTruthy()
  // SAFETY: the test reads only last_rating from the thread detail
  const thread = (await response.json()) as { last_rating: number | null }
  return thread.last_rating
}

function singleEntryPreview(suffix: number, title: string, issueId: number) {
  const entry = {
    cbl_position: 0,
    cbl_entry_id: 1,
    series_name: title,
    issue_number: '1',
    series_group_id: `persist-rated-${suffix}`,
    adoption_class: 'existing',
    adoption_decision: 'included_existing',
    adopted: true,
    resolved_issue_id: issueId,
    resolution_status: 'resolved_exact',
  }
  return {
    source: {
      source_list_id: 9601,
      source_repository: 'shared/cbls',
      source_path: `persist-${suffix}.cbl`,
      content_hash: 'persist-hash',
      revision_sha: 'persist-revision',
    },
    total_positions: 1,
    entries: [entry],
    summary: {
      reused_existing_count: 1,
      missing_would_create_count: 0,
      excluded_count: 0,
      unresolved_count: 0,
      awaiting_opt_in_count: 0,
      final_adopted_count: 1,
      final_adopted_order: [0],
      reused_existing_positions: [0],
      missing_would_create_positions: [],
      excluded_positions: [],
      unresolved_positions: [],
      awaiting_opt_in_positions: [],
    },
  }
}

/**
 * #6439: replacement Undo is server state, not editor-session state. After a
 * replacement is committed, 'Undo last save' must still be offered after
 * leaving for the Reading Lists index and returning, and again after a full
 * page reload. Undoing then restores the previous membership while leaving a
 * saved rating unchanged. No snapshot or undo endpoint is mocked: the real
 * replacement is what creates the durable snapshot the editor re-reads.
 */
test.describe('Replacement Undo persistence', () => {
  test('Undo survives navigation away and back and a reload, then restores membership without changing a saved rating', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const ratedTitle = `Persist Rated ${suffix}`
    const manualTitle = `Persist Manual ${suffix}`
    const rated = await createThread(page, {
      title: ratedTitle,
      issues_remaining: 1,
      total_issues: 1,
    })
    const manual = await createThread(page, {
      title: manualTitle,
      issues_remaining: 1,
      total_issues: 1,
    })
    const ratedIssueId = await getFirstIssueId(page, rated.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)
    const headers = await authHeaders(page)

    await offerThreadAsPending(page, rated.id)
    const rating = await page.request.patch(`/api/v2/issues/${ratedIssueId}`, {
      headers,
      data: { status: 'read', rating: 4.5, idempotency_key: `test-persist-${ratedIssueId}-${Date.now()}`, source: 'direct' },
    })
    expect(rating.ok(), await rating.text()).toBeTruthy()
    expect(await getLastRating(page, rated.id)).toBe(4.5)

    const planId = await createReadingPlan(page, `Persist Plan ${suffix}`)
    const listId = await createReadingList(page, `Persist List ${suffix}`, [
      ratedIssueId,
      manualIssueId,
    ])
    expect(await getReadingListIssueIds(page, listId)).toEqual([ratedIssueId, manualIssueId])

    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9601,
            name: 'Persist Source',
            source_path: `persist-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 1,
            content_hash: 'persist-hash',
            revision_sha: 'persist-revision',
          },
        ]),
      }),
    )
    await page.route('**/api/v1/issue-identity/cbl/9601/adoption-preview', (route) =>
      route.fulfill({ json: singleEntryPreview(suffix, ratedTitle, ratedIssueId) }),
    )

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Persist')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Persist Source/ }).click()
    await expect(page.getByTestId('cbl-replace-review')).toBeVisible()
    await dropSavedEntryAndConfirm(page, manualIssueId)
    await page.getByTestId('confirm-replace').click()

    const ordered = builder.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(ordered).toContainText(ratedTitle)
    await expect(ordered).not.toContainText(manualTitle)
    await expect(builder.getByRole('button', { name: 'Undo last save' })).toBeVisible()
    expect(await getReadingListIssueIds(page, listId)).toEqual([ratedIssueId])

    // Leave the editor for the Reading Lists index and return to the same
    // plan editor. Undo must be re-offered from server state, not from the
    // editor session that committed the replacement.
    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
    await expect(page).toHaveURL(/\/reading-lists$/)
    await page.goto(`/continuity-plans/${planId}`, { waitUntil: 'domcontentloaded' })

    const returnedBuilder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await returnedBuilder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await returnedBuilder.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))
    await expect(returnedBuilder.getByRole('button', { name: 'Undo last save' })).toBeVisible()

    // A full reload loses all client-side editor state; Undo must still be
    // restored from the server snapshot when the list is reopened.
    await page.reload({ waitUntil: 'domcontentloaded' })
    const reloadedBuilder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await reloadedBuilder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await reloadedBuilder.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))
    await expect(reloadedBuilder.getByRole('button', { name: 'Undo last save' })).toBeVisible()

    await reloadedBuilder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(reloadedBuilder.getByRole('status')).toContainText(
      'Read history and ratings were not changed',
    )
    await expect(
      reloadedBuilder.getByRole('list', { name: 'Custom CBL ordered issues' }),
    ).toContainText(manualTitle)
    expect(await getReadingListIssueIds(page, listId)).toEqual([ratedIssueId, manualIssueId])
    expect(await getLastRating(page, rated.id)).toBe(4.5)
    await expect(reloadedBuilder.getByRole('button', { name: 'Undo last save' })).not.toBeVisible()
  })
})
