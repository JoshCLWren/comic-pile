import { test, expect } from './fixtures'
import { authHeaders, createThread, getFirstIssueId } from './helpers'
import { dropSavedEntryAndConfirm, offerThreadAsPending } from './pendingOffer'
import { refreshSourceRevision, seedCblSourceList } from './cblSourceSeed'
import {
  createReadingList,
  createReadingPlan,
  getReadingList,
  getThread,
  openReplacementReview,
  replacementSourceName,
} from './cblReplaceReviewHelpers'

test.describe('CBL replacement review safety', () => {
  test('stale source rejection leaves the owned list untouched', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Source Stale First ${suffix}`
    const secondTitle = `Source Stale Second ${suffix}`
    const first = await createThread(page, {
      title: firstTitle,
      issues_remaining: 1,
      total_issues: 1,
    })
    const second = await createThread(page, {
      title: secondTitle,
      issues_remaining: 1,
      total_issues: 1,
    })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)

    const listId = await createReadingList(
      page,
      `Source Stale List ${suffix}`,
      'stale source target',
      [firstIssueId, secondIssueId],
    )

    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9251,
            name: 'Source Stale CBL',
            source_path: `source-stale-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 1,
            content_hash: 'source-stale-hash',
            revision_sha: 'source-stale-revision',
          },
        ]),
      }),
    )
    await page.route('**/api/v1/issue-identity/cbl/9251/adoption-preview', (route) =>
      route.fulfill({
        json: previewBody(9251, [
          {
            cbl_position: 0,
            cbl_entry_id: 1,
            series_name: firstTitle,
            issue_number: '1',
            series_group_id: `source-stale-first-${suffix}`,
            adoption_class: 'existing',
            adoption_decision: 'included_existing',
            adopted: true,
            resolved_issue_id: firstIssueId,
            resolution_status: 'resolved_exact',
          },
        ]),
      }),
    )

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Source Stale')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Source Stale CBL/ }).click()
    await expect(page.getByTestId('cbl-replace-review')).toBeVisible()

    // Tamper the real commit request so the server sees a stale source
    // revision. The real v2 replacement endpoint must reject it atomically.
    let tampered = false
    await page.route(`**/api/v2/reading-lists/${listId}/replacements`, async (route) => {
      const request = route.request()
      if (request.method() === 'POST' && !tampered) {
        tampered = true
        // SAFETY: Playwright route body is the JSON the app under test sent as a ReplacementCommitPayload.
        const body = request.postDataJSON() as ReplacementCommitPayload
        body.content_hash = 'tampered-content-hash'
        body.revision_sha = 'tampered-revision-sha'
        const response = await route.fetch({
          postData: JSON.stringify(body),
          headers: { ...request.headers(), 'content-type': 'application/json' },
        })
        await route.fulfill({ response })
        return
      }
      await route.continue()
    })

    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('alert')).toContainText('CBL source changed after you reviewed it')
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
      secondIssueId,
    ])
  })

  test('retry after a dropped commit response replays safely without double-writing', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Retry First ${suffix}`
    const secondTitle = `Retry Second ${suffix}`
    const first = await createThread(page, {
      title: firstTitle,
      issues_remaining: 1,
      total_issues: 1,
    })
    const second = await createThread(page, {
      title: secondTitle,
      issues_remaining: 1,
      total_issues: 1,
    })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)

    const listId = await createReadingList(
      page,
      `Retry List ${suffix}`,
      'retry safety target',
      [firstIssueId, secondIssueId],
    )

    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9261,
            name: 'Retry Source',
            source_path: `retry-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 1,
            content_hash: 'retry-hash',
            revision_sha: 'retry-revision',
          },
        ]),
      }),
    )
    await page.route('**/api/v1/issue-identity/cbl/9261/adoption-preview', (route) =>
      route.fulfill({
        json: previewBody(9261, [
          {
            cbl_position: 0,
            cbl_entry_id: 1,
            series_name: firstTitle,
            issue_number: '1',
            series_group_id: `retry-first-${suffix}`,
            adoption_class: 'existing',
            adoption_decision: 'included_existing',
            adopted: true,
            resolved_issue_id: firstIssueId,
            resolution_status: 'resolved_exact',
          },
        ]),
      }),
    )

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Retry')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Retry Source/ }).click()
    await expect(page.getByTestId('cbl-replace-review')).toBeVisible()

    // Commit once on the real server, then drop the response so the client
    // sees a network failure. The next confirm retries the same reviewed
    // commit (same idempotency key) and must replay safely.
    let commitCalls = 0
    await page.route(`**/api/v2/reading-lists/${listId}/replacements`, async (route) => {
      const request = route.request()
      if (request.method() === 'POST') {
        commitCalls += 1
        if (commitCalls === 1) {
          await route.fetch()
          await route.abort('failed')
          return
        }
      }
      await route.continue()
    })

    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('alert')).toContainText(/Unable to replace this Reading List/i)

    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')
    expect(commitCalls).toBeGreaterThanOrEqual(2)
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
    ])
  })

  test('Undo restores list membership without erasing a saved rating', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const ratedTitle = `Rated Keep ${suffix}`
    const manualTitle = `Rated Manual ${suffix}`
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
      data: { status: 'read', rating: 4.5, idempotency_key: `test-cbl-${ratedIssueId}-${Date.now()}`, source: 'direct' },
    })
    expect(rating.ok(), await rating.text()).toBeTruthy()
    const threadAfterRating = await page.request.get(`/api/v2/threads/${rated.id}`, { headers })
    expect(threadAfterRating.ok(), await threadAfterRating.text()).toBeTruthy()
    // SAFETY: the test reads only last_rating from the thread detail
    expect(((await threadAfterRating.json()) as { last_rating: number | null }).last_rating).toBe(4.5)
    const sessionsBefore = await page.request.get('/api/v2/readingSessions?limit=100', { headers })
    expect(sessionsBefore.ok(), await sessionsBefore.text()).toBeTruthy()
    // SAFETY: the test compares only the durable session count before/after Undo
    const sessionsBeforeBody = (await sessionsBefore.json()) as { items?: unknown[]; sessions?: unknown[] }
    const sessionsBeforeCount = sessionsBeforeBody.items?.length ?? sessionsBeforeBody.sessions?.length ?? 0

    await createReadingPlan(page, `Rated Plan ${suffix}`)
    const listId = await createReadingList(
      page,
      `Rated List ${suffix}`,
      'undo keeps rating',
      [ratedIssueId, manualIssueId],
      'loose',
    )

    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9301,
            name: 'Rated Source',
            source_path: `rated-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 1,
            content_hash: 'rated-hash',
            revision_sha: 'rated-revision',
          },
        ]),
      }),
    )
    await page.route('**/api/v1/issue-identity/cbl/9301/adoption-preview', (route) =>
      route.fulfill({
        json: previewBody(9301, [
          {
            cbl_position: 0,
            cbl_entry_id: 1,
            series_name: ratedTitle,
            issue_number: '1',
            series_group_id: `rated-keep-${suffix}`,
            adoption_class: 'existing',
            adoption_decision: 'included_existing',
            adopted: true,
            resolved_issue_id: ratedIssueId,
            resolution_status: 'resolved_exact',
          },
        ]),
      }),
    )

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Rated')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Rated Source/ }).click()
    await dropSavedEntryAndConfirm(page, manualIssueId)
    await page.getByTestId('confirm-replace').click()
    await expect(
      builder.getByRole('list', { name: 'Custom CBL ordered issues' }),
    ).not.toContainText(manualTitle)

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(builder.getByRole('status')).toContainText('Read history and ratings were not changed')
    await expect(
      builder.getByRole('list', { name: 'Custom CBL ordered issues' }),
    ).toContainText(manualTitle)
    // Undo returns the editor to the exact owned Reading List, not another same-named list.
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(listId))

    const threadAfterUndo = await page.request.get(`/api/v2/threads/${rated.id}`, { headers })
    expect(threadAfterUndo.ok(), await threadAfterUndo.text()).toBeTruthy()
    // SAFETY: the test reads only last_rating from the thread detail
    expect(((await threadAfterUndo.json()) as { last_rating: number | null }).last_rating).toBe(4.5)
    const sessionsAfter = await page.request.get('/api/v2/readingSessions?limit=100', { headers })
    expect(sessionsAfter.ok(), await sessionsAfter.text()).toBeTruthy()
    // SAFETY: the test compares only the durable session count before/after Undo
    const sessionsAfterBody = (await sessionsAfter.json()) as { items?: unknown[]; sessions?: unknown[] }
    const sessionsAfterCount = sessionsAfterBody.items?.length ?? sessionsAfterBody.sessions?.length ?? 0
    expect(sessionsAfterCount).toBe(sessionsBeforeCount)
  })
})
