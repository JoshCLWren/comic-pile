import { test, expect } from './fixtures'
import type { ReplacementCommitPayload } from '../services/api-custom-cbl'
import { createThread } from './helpers'
import {
  catalogPage,
  getFirstIssueId,
  createReadingList,
  getReadingList,
  previewBody,
  mockReplacementPreview,
  mockReplacementCommit,
} from './cblReplaceReviewSupport'

/**
 * #6093: stale-source rejection and dropped-response retry for the
 * transactional CBL replacement flow.
 */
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

    // Mock the replacement preview endpoint so the review panel can render
    const expectedUpdatedAt = new Date().toISOString()
    await mockReplacementPreview(page, listId, 9251, [
      {
        issue_id: firstIssueId,
        position: 0,
        series_name: firstTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: false,
      },
      {
        issue_id: secondIssueId,
        position: 1,
        series_name: secondTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: false,
      },
    ], [
      {
        issue_id: firstIssueId,
        position: 0,
        series_name: firstTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: false,
      },
    ], {
      expectedUpdatedAt,
      contentHash: 'source-stale-hash',
      revisionSha: 'source-stale-revision',
      omittedManualIssueIds: [secondIssueId],
      overlapDecisions: {},
    })
    // Mock commit to return 409 for stale source (the test tampers the request)
    // The mock will be overridden by the test's route handler for the tampered request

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
        // SAFETY: the app's own replacement commit just built this request body
        // from ReplacementCommitPayload; the test only overwrites provenance.
        const body = request.postDataJSON() as ReplacementCommitPayload
        body.content_hash = 'tampered-content-hash'
        body.revision_sha = 'tampered-revision-sha'
        // Drop content-length from the original headers since postData is replaced
        // with a longer body; let Playwright recompute it.
        const { 'content-length': _unused, ...forwardHeaders } = request.headers()
        const response = await route.fetch({
          postData: JSON.stringify(body),
          headers: { ...forwardHeaders, 'content-type': 'application/json' },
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

    // Mock the replacement preview endpoint so the review panel can render
    const expectedUpdatedAt = new Date().toISOString()
    await mockReplacementPreview(page, listId, 9261, [
      {
        issue_id: firstIssueId,
        position: 0,
        series_name: firstTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: false,
      },
      {
        issue_id: secondIssueId,
        position: 1,
        series_name: secondTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: false,
      },
    ], [
      {
        issue_id: firstIssueId,
        position: 0,
        series_name: firstTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: false,
      },
    ], {
      expectedUpdatedAt,
      contentHash: 'retry-hash',
      revisionSha: 'retry-revision',
      omittedManualIssueIds: [secondIssueId],
      overlapDecisions: {},
    })
    // Mock commit - the test's route handler will override for the retry logic
    await mockReplacementCommit(page, listId, 9261, [firstIssueId], [firstIssueId], {
      updatedAt: expectedUpdatedAt,
    })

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
