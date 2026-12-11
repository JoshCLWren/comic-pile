import { test, expect } from './fixtures'
import { createThread } from './helpers'
import {
  authHeaders,
  catalogPage,
  createReadingList,
  createReadingPlan,
  getFirstIssueId,
  getReadingList,
  previewBody,
} from './cbl-replace-review.fixtures'

/**
 * #6093: replacement safety through the real v2 preview/commit endpoints.
 * Saved manual extras are kept unless the reader explicitly opts out, an
 * exact retry replays instead of writing again, and a concurrent writer with
 * the pre-commit version is rejected whole.
 */
test.describe('CBL replacement review safety', () => {
  test('saved manual extras need explicit opt-out and a retried commit never writes twice', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const keptTitle = `Optout Kept ${suffix}`
    const manualTitle = `Optout Manual ${suffix}`
    const kept = await createThread(page, { title: keptTitle, issues_remaining: 1, total_issues: 1 })
    const manual = await createThread(page, { title: manualTitle, issues_remaining: 1, total_issues: 1 })
    const keptIssueId = await getFirstIssueId(page, kept.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)

    await createReadingPlan(page, `Optout Plan ${suffix}`)
    const listId = await createReadingList(
      page,
      `Optout List ${suffix}`,
      'manual extra opt-out target',
      [keptIssueId, manualIssueId],
    )

    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9301,
            name: 'Optout Source',
            source_path: `fixture-9301.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 1,
            content_hash: 'fixture-hash-9301',
            revision_sha: 'fixture-revision-9301',
          },
        ]),
      }),
    )
    await page.route('**/api/v2/cblSources/9301/adoptionPreview', (route) =>
      route.fulfill({
        json: previewBody(9301, [
          {
            cbl_position: 0,
            cbl_entry_id: 1,
            series_name: keptTitle,
            issue_number: '1',
            series_group_id: `optout-kept-${suffix}`,
            adoption_class: 'existing',
            adoption_decision: 'included_existing',
            adopted: true,
            resolved_issue_id: keptIssueId,
            resolution_status: 'resolved_exact',
          },
        ]),
      }),
    )

    // The real v2 replacement endpoints serve the flow; nothing is mocked here.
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
    await page.getByLabel('Search global CBL sources').fill('Optout')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Optout Source/ }).click()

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
})
