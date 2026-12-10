// Browser acceptance coverage for the v2 transactional CBL replacement flow.
//
// Every assertion below exercises the real app against the real native service
// and Postgres: the shared CBL source list rows are seeded directly (no public
// endpoint creates one), then the browser drives the real review panel, the
// real v2 preview/commit/undo endpoints and, in the plan tests, the real plan
// application. Nothing is mocked at the network boundary.
import { test, expect } from './fixtures'
import type { Page } from '@playwright/test'
import { authHeaders, createThread, getFirstIssueId } from './helpers'
import { dropSavedEntryAndConfirm, offerThreadAsPending } from './pendingOffer'
import { refreshSourceRevision, seedCblSourceList } from './cblSourceSeed'
import {
  applyReadingList,
  createReadingList,
  createReadingPlan,
  getReadingList,
  getThread,
  isThreadBlocked,
  openReplacementReview,
} from './replacementReviewHelpers'

const replacementSourceName = (suffix: number, label: string): string =>
  `${label} Source ${suffix}`

type CapturedCommit = { body: string | null; snapshotId: number | null }

type PreviewCapture = {
  contentHash: string | null
  revisionSha: string | null
  expectedUpdatedAt: string | null
  sourceListId: number | null
}

test.describe('CBL replacement review', () => {
  test('replaces one owned Reading List and undoes the replacement only', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'replacement-snapshots' },
    )
    const suffix = Date.now()
    const firstTitle = `Replace First ${suffix}`
    const removedTitle = `Replace Removed ${suffix}`
    const manualTitle = `Replace Manual ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const removed = await createThread(page, { title: removedTitle, issues_remaining: 1, total_issues: 1 })
    const manual = await createThread(page, { title: manualTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const removedIssueId = await getFirstIssueId(page, removed.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)

    await page.goto('/reading-lists', { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await page.getByLabel('New custom CBL name').fill(`Replace Review List ${suffix}`)
    await page.getByRole('button', { name: 'Create', exact: true }).click()
    await expect(page).toHaveURL(/\/reading-lists\/\d+/)
    for (const series of [firstTitle, removedTitle, manualTitle]) {
      await page.getByLabel('Search issues for custom CBL').fill(series)
      await page.getByRole('button', { name: 'Find issues' }).click()
      const resultButton = page.getByRole('button', { name: new RegExp(`${series} #1`) })
      await expect(resultButton).toBeVisible()
      await resultButton.click()
    }
    await expect(builder.getByRole('list', { name: 'Custom CBL ordered issues' })).toContainText(manualTitle)
    await page.getByRole('button', { name: 'Save custom CBL' }).click()
    await expect(builder.getByRole('status')).toContainText('Custom CBL saved.')

    seedCblSourceList({
      name: replacementSourceName(suffix, 'Replace Review'),
      entries: [
        { seriesName: firstTitle, issueNumber: '1' },
        { seriesName: removedTitle, issueNumber: '1' },
      ],
    })

    await openReplacementReview(page, replacementSourceName(suffix, 'Replace Review'))
    await expect(page.getByTestId(`before-${firstIssueId}`)).toBeVisible()
    await expect(page.getByTestId(`after-${removedIssueId}`)).toBeVisible()
    await expect(page.getByTestId(`manual-${manualIssueId}`)).toBeVisible()
    await expect(page.getByTestId(`saved-${firstIssueId}`)).toBeVisible()
    await expect(page.getByTestId('cbl-replace-graph-impact')).toContainText('Waits-on links')

    await page.getByTestId(`toggle-${removedIssueId}`).uncheck()
    console.log('removed manual count:', await page.getByTestId(`manual-${removedIssueId}`).count())
    console.log('removed saved count:', await page.getByTestId(`saved-${removedIssueId}`).count())
    await page.getByTestId('confirm-replace').click()
    await page.waitForTimeout(1000)
    console.log('ALERTS:', await page.getByRole('alert').allTextContents())
    await expect(page.getByRole('status').filter({ hasText: 'Replaced this Reading List' })).toBeVisible()

    const ordered = builder.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(ordered).toContainText(firstTitle)
    await expect(ordered).toContainText(manualTitle)
    await expect(ordered).not.toContainText(removedTitle)

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(page.getByRole('status').filter({ hasText: 'Read history and ratings were not changed' })).toBeVisible()
    await expect(ordered).toContainText(removedTitle)
  })

  test('replaces one of two identically named lists without changing the other', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'replacement-snapshots' },
    )
    const suffix = Date.now()
    const firstTitle = `Same Name First ${suffix}`
    const secondTitle = `Same Name Second ${suffix}`
    const replacementTitle = `Same Name Replacement ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const second = await createThread(page, { title: secondTitle, issues_remaining: 1, total_issues: 1 })
    const replacement = await createThread(page, { title: replacementTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)
    const replacementIssueId = await getFirstIssueId(page, replacement.id)

    const sharedName = `Same Name List ${suffix}`
    const firstListId = await createReadingList(page, sharedName, 'first owned list', [firstIssueId])
    const secondListId = await createReadingList(page, sharedName, 'second owned list', [secondIssueId])
    expect(firstListId).not.toBe(secondListId)

    seedCblSourceList({
      name: replacementSourceName(suffix, 'Same Name'),
      entries: [{ seriesName: replacementTitle, issueNumber: '1' }],
    })

    await page.goto(`/reading-lists/${firstListId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await expect(builder.getByRole('button', { name: 'Replace using CBL' })).toBeVisible()

    await openReplacementReview(page, replacementSourceName(suffix, 'Same Name'))
    await dropSavedEntryAndConfirm(page, firstIssueId)
    await page.getByTestId('confirm-replace').click()
    await expect(page.getByRole('status').filter({ hasText: 'Replaced this Reading List' })).toBeVisible()

    const replacedFirst = await getReadingList(page, firstListId)
    const untouchedSecond = await getReadingList(page, secondListId)
    expect(replacedFirst.entries.map((entry) => entry.issue_id)).toEqual([replacementIssueId])
    expect(untouchedSecond.entries.map((entry) => entry.issue_id)).toEqual([secondIssueId])
    expect(untouchedSecond.name).toBe(sharedName)

    // Reopening the review targets the same owned list and shows the saved
    // membership; canceling must not write again.
    await openReplacementReview(page, replacementSourceName(suffix, 'Same Name'))
    await expect(page.getByTestId(`before-${replacementIssueId}`)).toBeVisible()
    await page.getByTestId('cancel-replace').click()
    await expect(page.getByTestId('cbl-replace-review')).not.toBeVisible()
    expect((await getReadingList(page, firstListId)).entries.map((entry) => entry.issue_id)).toEqual([
      replacementIssueId,
    ])
  })

  test('cancel and a stale list version leave the owned list untouched', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'replacement-snapshots' },
    )
    const suffix = Date.now()
    const firstTitle = `Stale First ${suffix}`
    const secondTitle = `Stale Second ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const second = await createThread(page, { title: secondTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)

    const listId = await createReadingList(
      page,
      `Stale List ${suffix}`,
      'cancel and stale target',
      [firstIssueId, secondIssueId],
      'loose',
    )
    seedCblSourceList({
      name: replacementSourceName(suffix, 'Stale'),
      entries: [{ seriesName: firstTitle, issueNumber: '1' }],
    })

    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await expect(builder.getByRole('button', { name: 'Replace using CBL' })).toBeVisible()

    // Cancel must not write.
    await openReplacementReview(page, replacementSourceName(suffix, 'Stale'))
    await page.getByTestId('cancel-replace').click()
    await expect(page.getByTestId('cbl-replace-review')).not.toBeVisible()
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
      secondIssueId,
    ])

    // Reopen so the review captures fresh tokens, then change only the
    // description behind the review; the confirm must hit the version guard.
    await openReplacementReview(page, replacementSourceName(suffix, 'Stale'))
    const before = await getReadingList(page, listId)
    const headers = await authHeaders(page)
    const put = await page.request.put(`/api/v2/reading-lists/${listId}`, {
      headers,
      data: {
        name: `Stale List ${suffix}`,
        description: 'external description change',
        mode: 'loose',
        issue_ids: [firstIssueId, secondIssueId],
        entry_intents: Object.fromEntries(
          [firstIssueId, secondIssueId].map((issueId) => [issueId, { gate: 'none', skipped: false }]),
        ),
        checkpoint_issue_ids: [],
      },
    })
    expect(put.ok(), await put.text()).toBeTruthy()
    const after = await getReadingList(page, listId)
    expect(after.updated_at).not.toBe(before.updated_at)
    expect(after.entries.map((entry) => entry.issue_id)).toEqual([firstIssueId, secondIssueId])

    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'status of 409 (Conflict)' },
      { category: 'console', message: 'AxiosError: Request failed with status code 409' },
    )
    await page.getByTestId('confirm-replace').click()
    await expect(page.getByRole('alert').filter({ hasText: 'changed after you reviewed it' })).toBeVisible()
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
      secondIssueId,
    ])
  })

  test('a stale source revision is rejected without writes', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'replacement-snapshots' },
    )
    const suffix = Date.now()
    const firstTitle = `Stale Source First ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)

    const listId = await createReadingList(page, `Stale Source List ${suffix}`, 'stale source', [firstIssueId], 'loose')
    const seeded = seedCblSourceList({
      name: replacementSourceName(suffix, 'Stale Source'),
      entries: [{ seriesName: firstTitle, issueNumber: '1' }],
    })

    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await expect(builder.getByRole('button', { name: 'Replace using CBL' })).toBeVisible()
    await openReplacementReview(page, replacementSourceName(suffix, 'Stale Source'))

    // Simulate the shared catalog refresh that lands after the review opened.
    refreshSourceRevision(seeded.sourceListId)

    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'status of 409 (Conflict)' },
      { category: 'console', message: 'AxiosError: Request failed with status code 409' },
    )
    await page.getByTestId('confirm-replace').click()
    await expect(
      page.getByRole('alert').filter({ hasText: 'The CBL source changed after you reviewed it' }),
    ).toBeVisible()
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
    ])
  })

  test('Undo after a new rating keeps the saved rating', async ({ authenticatedPage, allowExpectedBrowserFailures }) => {
    const page = authenticatedPage
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'replacement-snapshots' },
    )
    const suffix = Date.now()
    const ratedTitle = `Rated Keep ${suffix}`
    const manualTitle = `Rated Manual ${suffix}`
    const rated = await createThread(page, { title: ratedTitle, issues_remaining: 1, total_issues: 1 })
    const manual = await createThread(page, { title: manualTitle, issues_remaining: 1, total_issues: 1 })
    const ratedIssueId = await getFirstIssueId(page, rated.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)
    const headers = await authHeaders(page)

    const sessionInit = await page.request.post('/api/v2/readingSessions', {
      headers: await authHeaders(page),
      data: { timezone: 'UTC' },
    })
    expect(sessionInit.ok(), await sessionInit.text()).toBeTruthy()
    await offerThreadAsPending(page, rated.id)
    const rating = await page.request.patch(`/api/v2/issues/${ratedIssueId}`, {
      headers,
      data: {
        status: 'read',
        rating: 4.5,
        idempotency_key: `test-cbl-${ratedIssueId}-${Date.now()}`,
        source: 'direct',
      },
    })
    expect(rating.ok(), await rating.text()).toBeTruthy()
    expect((await getThread(page, rated.id)).last_rating).toBe(4.5)

    const listId = await createReadingList(
      page,
      `Rated List ${suffix}`,
      'undo keeps rating',
      [ratedIssueId, manualIssueId],
      'loose',
    )
    seedCblSourceList({
      name: replacementSourceName(suffix, 'Rated'),
      entries: [{ seriesName: ratedTitle, issueNumber: '1' }],
    })

    await page.goto(`/reading-lists/${listId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await expect(builder.getByRole('button', { name: 'Replace using CBL' })).toBeVisible()
    await openReplacementReview(page, replacementSourceName(suffix, 'Rated'))

    await dropSavedEntryAndConfirm(page, manualIssueId)
    await page.getByTestId('confirm-replace').click()
    await expect(page.getByRole('status').filter({ hasText: 'Replaced this Reading List' })).toBeVisible()
    await expect(
      builder.getByRole('list', { name: 'Custom CBL ordered issues' }),
    ).not.toContainText(manualTitle)

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(page.getByRole('status').filter({ hasText: 'Read history and ratings were not changed' })).toBeVisible()
    await expect(builder.getByRole('list', { name: 'Custom CBL ordered issues' })).toContainText(manualTitle)
    expect((await getThread(page, rated.id)).last_rating).toBe(4.5)
  })

  test('retry and concurrent commits replay the first write instead of writing twice', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'replacement-snapshots' },
    )
    const suffix = Date.now()
    const firstTitle = `Race First ${suffix}`
    const manualTitle = `Race Manual ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const manual = await createThread(page, { title: manualTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)

    // Phase A: an exact retry of the captured commit replays the stored response.
    const firstListId = await createReadingList(
      page,
      `Race List A ${suffix}`,
      'retry safety',
      [firstIssueId, manualIssueId],
      'loose',
    )
    seedCblSourceList({
      name: replacementSourceName(suffix, 'Race A'),
      entries: [{ seriesName: firstTitle, issueNumber: '1' }],
    })

    await page.goto(`/reading-lists/${firstListId}`, { waitUntil: 'domcontentloaded' })
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await expect(builder.getByRole('button', { name: 'Replace using CBL' })).toBeVisible()

    const captured: CapturedCommit = { body: null, snapshotId: null }
    page.on('request', (request) => {
      if (request.method() !== 'POST') return
      const url = new URL(request.url())
      if (url.pathname.endsWith('/replacements')) {
        const body = request.postData()
        if (body) captured.body = body
      }
    })
    page.on('response', (response) => {
      if (response.request().method() !== 'POST') return
      if (!new URL(response.url()).pathname.endsWith('/replacements')) return
      if (response.status() !== 200) return
      void response.json().then((payload: { snapshot_id?: number }) => {
        captured.snapshotId = payload.snapshot_id ?? null
      })
    })

    await openReplacementReview(page, replacementSourceName(suffix, 'Race A'))
    await page.getByTestId('confirm-replace').click()
    await expect(page.getByRole('status').filter({ hasText: 'Replaced this Reading List' })).toBeVisible()
    await expect.poll(() => captured.snapshotId).toBeGreaterThan(0)
    const replayBody = captured.body
    if (replayBody === null) throw new Error('replacement commit capture failed')
    const resent = await page.request.post(`/api/v2/reading-lists/${firstListId}/replacements`, {
      headers: await authHeaders(page),
      data: replayBody,
    })
    expect(resent.ok(), await resent.text()).toBeTruthy()
    // SAFETY: the replay body is the real v2 replacement commit response
    const replayPayload = (await resent.json()) as { replayed?: boolean; snapshot_id: number }
    expect(replayPayload.replayed).toBe(true)
    expect(replayPayload.snapshot_id).toBe(captured.snapshotId)
    expect((await getReadingList(page, firstListId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
      manualIssueId,
    ])

    // Phase B: two concurrent posts with the same tokens and idempotency key.
    const secondTitle = `Race B First ${suffix}`
    const second = await createThread(page, { title: secondTitle, issues_remaining: 1, total_issues: 1 })
    const secondIssueId = await getFirstIssueId(page, second.id)
    const secondListId = await createReadingList(
      page,
      `Race List B ${suffix}`,
      'concurrency safety',
      [secondIssueId],
      'loose',
    )
    seedCblSourceList({
      name: replacementSourceName(suffix, 'Race B'),
      entries: [{ seriesName: secondTitle, issueNumber: '1' }],
    })

    await page.goto(`/reading-lists/${secondListId}`, { waitUntil: 'domcontentloaded' })
    const secondBuilder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await expect(secondBuilder.getByRole('button', { name: 'Replace using CBL' })).toBeVisible()

    const previewCaptured: PreviewCapture = {
      contentHash: null,
      revisionSha: null,
      expectedUpdatedAt: null,
      sourceListId: null,
    }
    page.on('response', (response) => {
      if (response.request().method() !== 'POST') return
      const url = new URL(response.url())
      if (!url.pathname.endsWith('/replacements:preview')) return
      if (response.status() !== 200) return
      void response.json().then((payload: { content_hash?: string; revision_sha?: string; expected_updated_at?: string; source_list_id?: number }) => {
        const contentHash = payload.content_hash
        const revisionSha = payload.revision_sha
        const expectedUpdatedAt = payload.expected_updated_at
        const sourceListId = payload.source_list_id
        if (
          contentHash === undefined || revisionSha === undefined
          || expectedUpdatedAt === undefined || sourceListId === undefined
        ) return
        previewCaptured.contentHash = contentHash
        previewCaptured.revisionSha = revisionSha
        previewCaptured.expectedUpdatedAt = expectedUpdatedAt
        previewCaptured.sourceListId = sourceListId
      })
    })

    await openReplacementReview(page, replacementSourceName(suffix, 'Race B'))
    await expect.poll(() => previewCaptured.contentHash).toBeTruthy()

    const contentHash = previewCaptured.contentHash
    const revisionSha = previewCaptured.revisionSha
    const expectedUpdatedAt = previewCaptured.expectedUpdatedAt
    const sourceListId = previewCaptured.sourceListId
    if (
      contentHash === null || revisionSha === null
      || expectedUpdatedAt === null || sourceListId === null
    ) {
      throw new Error('replacement preview capture failed')
    }

    const headers = await authHeaders(page)
    const body = {
      source_list_id: sourceListId,
      content_hash: contentHash,
      revision_sha: revisionSha,
      expected_updated_at: expectedUpdatedAt,
      issue_ids: [secondIssueId],
      entry_intents: {},
      confirm_manual_removals: false,
      idempotency_key: `race-${Date.now()}`,
      series_decisions: {},
      entry_decisions: {},
    }
    const [firstResponse, secondResponse] = await Promise.all([
      page.request.post(`/api/v2/reading-lists/${secondListId}/replacements`, { headers, data: body }),
      page.request.post(`/api/v2/reading-lists/${secondListId}/replacements`, { headers, data: body }),
    ])
    expect(firstResponse.ok(), await firstResponse.text()).toBeTruthy()
    expect(secondResponse.ok(), await secondResponse.text()).toBeTruthy()
    // SAFETY: both are the real v2 replacement commit responses
    const firstCommit = (await firstResponse.json()) as { replayed?: boolean; snapshot_id: number }
    // SAFETY: the second commit response is the same shape
    const secondCommit = (await secondResponse.json()) as { replayed?: boolean; snapshot_id: number }
    expect(firstCommit.snapshot_id).toBe(secondCommit.snapshot_id)
    expect(firstCommit.replayed !== secondCommit.replayed).toBe(true)
    expect((await getReadingList(page, secondListId)).entries.map((entry) => entry.issue_id)).toEqual([
      secondIssueId,
    ])
  })

  test('replacement graph impact agrees with Roll blocking after the list is applied', async ({
    authenticatedPage,
    allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'replacement-snapshots' },
    )
    const suffix = Date.now()
    const firstTitle = `Overlap First ${suffix}`
    const secondTitle = `Overlap Second ${suffix}`
    const first = await createThread(page, { title: firstTitle, issues_remaining: 1, total_issues: 1 })
    const second = await createThread(page, { title: secondTitle, issues_remaining: 1, total_issues: 1 })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)

    const planId = await createReadingPlan(page, `Overlap Plan ${suffix}`)
    const listId = await createReadingList(page, `Overlap List ${suffix}`, 'graph and roll agreement', [
      firstIssueId,
      secondIssueId,
    ], 'strict')
    await applyReadingList(page, listId, planId)
    expect(await isThreadBlocked(page, second.id)).toBe(true)

    seedCblSourceList({
      name: replacementSourceName(suffix, 'Overlap'),
      entries: [
        { seriesName: secondTitle, issueNumber: '1' },
        { seriesName: firstTitle, issueNumber: '1' },
      ],
    })

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

    await openReplacementReview(page, replacementSourceName(suffix, 'Overlap'))
    const impact = page.getByTestId('cbl-replace-graph-impact')
    await expect(impact).toContainText('1 gain a wait')
    await expect(impact).toContainText('1 lose every wait')

    await page.getByTestId('confirm-replace').click()
    await expect(page.getByRole('status').filter({ hasText: 'Replaced this Reading List' })).toBeVisible()

    await builder.getByRole('button', { name: 'Apply to this Reading Plan' }).click()
    await expect(page.getByRole('status').filter({ hasText: 'Applied to Reading Plan' })).toBeVisible()
    expect(await isThreadBlocked(page, first.id)).toBe(true)
    expect(await isThreadBlocked(page, second.id)).toBe(false)

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(page.getByRole('status').filter({ hasText: 'Read history and ratings were not changed' })).toBeVisible()
    const restored = await getReadingList(page, listId)
    expect(restored.entries.map((entry) => entry.issue_id)).toEqual([firstIssueId, secondIssueId])
  })
})
