import { test, expect } from './fixtures'
import type { ReplacementCommitPayload } from '../services/api-custom-cbl'

import { createThread } from './helpers'
import {
  catalogPage,
  createReadingList,
  getFirstIssueId,
  getReadingList,
  previewBody,
} from './cbl-replace-review-helpers'
import { EXPECTED_FRESH_LIST_SNAPSHOT_404, seedCblReplacementSource } from './cbl-fixture-db'

/**
 * #6093: retry/staleness safety scenarios for the transactional CBL replacement
 * commit. The real v2 replacement endpoint is exercised through the browser;
 * only the network is tampered with to simulate a stale source token or a
 * dropped response.
 */
test.describe('CBL replacement commit safety', () => {
  test('stale source rejection leaves the owned list untouched', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    allowExpectedBrowserFailures.allow(
      ...EXPECTED_FRESH_LIST_SNAPSHOT_404,
      // The server answers the tampered commit with a 409 by design.
      { category: 'console', message: '409' },
    )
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
    seedCblReplacementSource({
      listId: 9651,
      name: 'Source Stale CBL',
      contentHash: 'source-stale-hash',
      revisionSha: 'source-stale-revision',
      entries: [{ seriesName: firstTitle, issueNumber: '1' }],
    })

    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9651,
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
    await page.route('**/api/v1/issue-identity/cbl/9651/adoption-preview', (route) =>
      route.fulfill({
        json: previewBody(9651, [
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

    // Open the owned-list editor; it mounts the builder bound to this exact
    // list with the editor already open (initialListId implies open).
    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await expect(builder.getByRole('button', { name: 'Close custom CBLs' })).toBeVisible()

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
        // SAFETY: Playwright route body is the JSON commit payload the app sent.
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
    allowExpectedBrowserFailures,
  }) => {
    allowExpectedBrowserFailures.allow(
      ...EXPECTED_FRESH_LIST_SNAPSHOT_404,
      // The first commit response is dropped on purpose to simulate a lost network response.
      { category: 'requestfailed', message: '/replacements' },
      { category: 'console', message: '/replacements' },
    )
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
    seedCblReplacementSource({
      listId: 9661,
      name: 'Retry Source',
      contentHash: 'retry-hash',
      revisionSha: 'retry-revision',
      entries: [{ seriesName: firstTitle, issueNumber: '1' }],
    })

    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9661,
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
    await page.route('**/api/v1/issue-identity/cbl/9661/adoption-preview', (route) =>
      route.fulfill({
        json: previewBody(9661, [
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

    // Open the owned-list editor; it mounts the builder bound to this exact
    // list with the editor already open (initialListId implies open).
    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await expect(builder.getByRole('button', { name: 'Close custom CBLs' })).toBeVisible()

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
})
