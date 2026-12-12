import { test, expect } from './fixtures'
import { createThread } from './helpers'
import {
  allowNoReplacementSnapshotYet,
  allowSessionlessRollBootstrap,
  authHeaders,
  confirmComicVineIssue,
  createReadingList,
  createReadingPlan,
  getFirstIssueId,
  getReadingList,
} from './cbl-replace-review.fixtures'

/**
 * #6093: replacement safety through the real v2 preview/commit endpoints.
 * Saved manual extras are kept unless the reader explicitly opts out, an
 * exact retry replays instead of writing again, and a concurrent writer with
 * the pre-commit version is rejected whole.
 */
test.describe('CBL replacement review safety', () => {
  test('saved manual extras need explicit opt-out and a retried commit never writes twice', async ({
    authenticatedPage, allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    allowNoReplacementSnapshotYet(allowExpectedBrowserFailures)
    allowSessionlessRollBootstrap(allowExpectedBrowserFailures)
    const suffix = Date.now()
    const keptTitle = 'E2E Optout Kept'
    const manualTitle = `Optout Manual ${suffix}`
    const kept = await createThread(page, { title: keptTitle, issues_remaining: 1, total_issues: 1 })
    const manual = await createThread(page, { title: manualTitle, issues_remaining: 1, total_issues: 1 })
    const keptIssueId = await getFirstIssueId(page, kept.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)

    const planId = await createReadingPlan(page, `Optout Plan ${suffix}`)
    expect(planId).toBeGreaterThan(0)
    const listId = await createReadingList(
      page,
      `Optout List ${suffix}`,
      'manual extra opt-out target',
      [keptIssueId, manualIssueId],
    )

    // The real ingested fixture source (fixtures/cbl-mirror) names the kept
    // issue by ComicVine id; nothing about the source is mocked.
    await confirmComicVineIssue(page, keptIssueId, 99600001)

    // The real v2 replacement endpoints serve the flow.
    const replacementCalls: Array<{ url: string; body: unknown }> = []
    page.on('request', (request) => {
      if (request.method() === 'POST' && /\/api\/v2\/reading-lists\/\d+\/replacements/.test(request.url())) {
        replacementCalls.push({ url: new URL(request.url()).pathname, body: request.postDataJSON() })
      }
    })

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('E2E Replace Review Optout')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /E2E Replace Review Optout/ }).click()

    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toBeVisible()
    await expect(review.getByTestId(`manual-${manualIssueId}`)).toBeVisible()
    // Saved manual extras stay checked by default.
    await expect(review.getByTestId(`toggle-${manualIssueId}`)).toBeChecked()
    await expect(review.getByTestId('cbl-replace-manual-removal')).toHaveCount(0)

    // Dropping one blocks confirmation until the reader explicitly opts out.
    await review.getByTestId(`toggle-${manualIssueId}`).uncheck()
    await expect(review.getByTestId('cbl-replace-manual-removal')).toContainText(manualTitle)
    await expect(review.getByTestId('confirm-replace')).toBeDisabled()
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      keptIssueId,
      manualIssueId,
    ])
    await review.getByTestId('confirm-manual-removal').check()
    await expect(review.getByTestId('confirm-replace')).toBeEnabled()
    await review.getByTestId('confirm-replace').click()

    const ordered = builder.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(ordered).toContainText(keptTitle)
    await expect(ordered).not.toContainText(manualTitle)
    const committedList = await getReadingList(page, listId)
    expect(committedList.entries.map((entry) => entry.issue_id)).toEqual([keptIssueId])

    expect(replacementCalls.map((call) => call.url)).toEqual([
      `/api/v2/reading-lists/${listId}/replacements:preview`,
      `/api/v2/reading-lists/${listId}/replacements`,
    ])
    // SAFETY: the test reads only the commit fields listed in this type.
    const commitBody = replacementCalls[1].body as {
      issue_ids: number[]
      confirm_manual_removals: boolean
      idempotency_key: string
    }
    expect(commitBody.issue_ids).toEqual([keptIssueId])
    expect(commitBody.confirm_manual_removals).toBe(true)
    expect(commitBody.idempotency_key).toBeTruthy()

    // A retry with the same idempotency key replays the first commit instead
    // of writing again, even though the list version has already advanced.
    const headers = await authHeaders(page)
    const retry = await page.request.post(`/api/v2/reading-lists/${listId}/replacements`, {
      headers,
      data: commitBody,
    })
    expect(retry.ok(), await retry.text()).toBeTruthy()
    // SAFETY: the test reads only the replay fields listed in this type.
    const replayed = (await retry.json()) as { replayed: boolean; applied_issue_ids: number[] }
    expect(replayed.replayed).toBe(true)
    expect(replayed.applied_issue_ids).toEqual([keptIssueId])

    // A concurrent writer holding the pre-commit version is rejected whole.
    const concurrent = await page.request.post(`/api/v2/reading-lists/${listId}/replacements`, {
      headers,
      data: { ...commitBody, issue_ids: [manualIssueId], idempotency_key: `concurrent-${suffix}` },
    })
    expect(concurrent.status(), await concurrent.text()).toBe(409)
    const afterRetries = await getReadingList(page, listId)
    expect(afterRetries.entries.map((entry) => entry.issue_id)).toEqual([keptIssueId])
    expect(afterRetries.updated_at).toBe(committedList.updated_at)
  })

  test('a stale CBL source revision is rejected without a list write', async ({
    authenticatedPage, allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    allowNoReplacementSnapshotYet(allowExpectedBrowserFailures)
    allowSessionlessRollBootstrap(allowExpectedBrowserFailures)
    const suffix = Date.now()
    const firstTitle = `Stale Source First ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)

    const planId = await createReadingPlan(page, `Stale Source Plan ${suffix}`)
    expect(planId).toBeGreaterThan(0)
    const listId = await createReadingList(
      page,
      `Stale Source List ${suffix}`,
      'stale source revision target',
      [firstIssueId],
    )

    // The ingested fixture source names the kept issue by ComicVine id; the
    // real v2 replacement preview resolves it.
    await confirmComicVineIssue(page, firstIssueId, 99600301)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

    // Capture the guard tokens from the real UI preview, then commit against
    // a revision_sha that no longer matches the ingested source.
    const previewResponse = page.waitForResponse(
      (response) =>
        response.request().method() === 'POST' && response.url().includes('/replacements:preview'),
    )
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('E2E Replace Review Stale')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /E2E Replace Review Stale/ }).click()
    await expect(page.getByTestId('confirm-replace')).toBeEnabled()
    // SAFETY: the test reads only the guard tokens from the preview response.
    const preview = (await (await previewResponse).json()) as {
      source_list_id: number
      content_hash: string
      revision_sha: string
      expected_updated_at: string
    }
    expect(preview.revision_sha).toBeTruthy()

    const headers = await authHeaders(page)
    const staleSource = await page.request.post(`/api/v2/reading-lists/${listId}/replacements`, {
      headers,
      data: {
        source_list_id: preview.source_list_id,
        content_hash: preview.content_hash,
        revision_sha: 'stale-source-revision-after-review',
        expected_updated_at: preview.expected_updated_at,
        issue_ids: [firstIssueId],
        confirm_manual_removals: true,
        idempotency_key: `stale-source-${suffix}`,
      },
    })
    expect(staleSource.status(), await staleSource.text()).toBe(409)
    // SAFETY: the test reads only the structured error code from the 409 body.
    const staleBody = (await staleSource.json()) as { detail: { code: string } }
    expect(staleBody.detail.code).toBe('cbl_source_revision_stale')

    // Nothing was written, and canceling the still-open review writes nothing.
    const untouched = await getReadingList(page, listId)
    expect(untouched.entries.map((entry) => entry.issue_id)).toEqual([firstIssueId])
    await page.getByTestId('cancel-replace').click()
    await expect(page.getByTestId('cbl-replace-review')).not.toBeVisible()
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
    ])
  })
})
