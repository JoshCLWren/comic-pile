import { test, expect } from './fixtures'
import type { ReadingListPredecessorChange } from '../services/api-custom-cbl'
import type { Page } from '@playwright/test'
import { createThread } from './helpers'
import {
  allowNoReplacementSnapshotYet,
  allowSessionlessRollBootstrap,
  applyReadingList,
  authHeaders,
  confirmComicVineIssue,
  createReadingList,
  createReadingPlan,
  getFirstIssueId,
  getIssueReadState,
  getLastRating,
  getOverlapDecisions,
  getReadingList,
  getReadingSessions,
  isThreadBlocked,
  saveOverlapDecision,
  seedThreadSeriesVolume,
} from './cbl-replace-review.fixtures'
import { dropSavedEntryAndConfirm, offerThreadAsPending } from './pendingOffer'

/**
 * #4027: the replace review is reachable from the Reading List editor, shows
 * exact before/after IDs plus manual extras and graph impact, replaces only the
 * selected list, and Undo restores list membership without touching history.
 */
test.describe('CBL replacement review', () => {
  test.beforeEach(({ allowExpectedBrowserFailures }) => {
    allowNoReplacementSnapshotYet(allowExpectedBrowserFailures)
    allowSessionlessRollBootstrap(allowExpectedBrowserFailures)
  })

  test('replaces one owned Reading List and undoes list membership only', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Replace First ${suffix}`
    const removedTitle = `Replace Removed ${suffix}`
    const manualTitle = `Replace Manual ${suffix}`
    const first = await createThread(page, {
      title: firstTitle,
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
    const firstIssueId = await getFirstIssueId(page, first.id)
    const removedIssueId = await getFirstIssueId(page, removed.id)
    const manualIssueId = await getFirstIssueId(page, manual.id)

    await createReadingPlan(page, `Replace Review Plan ${suffix}`)
    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('New custom CBL name').fill(`Replace Review List ${suffix}`)
    await page.getByRole('button', { name: 'Create' }).click()

    for (const series of [firstTitle, removedTitle, manualTitle]) {
      await page.getByLabel('Search issues for custom CBL').fill(series)
      await page.getByRole('button', { name: 'Find issues' }).click()
      await page.getByRole('button', { name: new RegExp(`${series} #1`) }).click()
    }
    await expect(builder.getByRole('list', { name: 'Custom CBL ordered issues' })).toContainText(
      manualTitle,
    )
    await page.getByRole('button', { name: 'Save custom CBL' }).click()
    await expect(builder.getByRole('status')).toContainText('Custom CBL saved.')

    // The ingested fixture source (fixtures/cbl-mirror) names these issues by
    // ComicVine id; the real v2 replacement preview resolves them.
    await confirmComicVineIssue(page, firstIssueId, 99600101)
    await confirmComicVineIssue(page, removedIssueId, 99600102)

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('E2E Replace Review Basic')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /E2E Replace Review Basic/ }).click()

    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toBeVisible()
    await expect(review.getByTestId(`before-${firstIssueId}`)).toContainText(`${firstIssueId}`)
    await expect(review.getByTestId(`after-${removedIssueId}`)).toContainText(`${removedIssueId}`)
    await expect(review.getByTestId(`manual-${manualIssueId}`)).toBeVisible()
    await expect(review.getByTestId(`saved-${firstIssueId}`)).toBeVisible()
    await expect(review.getByTestId('cbl-replace-graph-impact')).toContainText('Waits-on links')

    await review.getByTestId(`toggle-${removedIssueId}`).uncheck()
    await review.getByRole('button', { name: 'Confirm replacement of this list' }).click()

    const ordered = builder.getByRole('list', { name: 'Custom CBL ordered issues' })
    await expect(ordered).toContainText(firstTitle)
    await expect(ordered).toContainText(manualTitle)
    await expect(ordered).not.toContainText(removedTitle)

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(ordered).toContainText(removedTitle)
    await expect(builder.getByRole('status')).toContainText('Read history and ratings were not changed')
  })

  test('replaces one of two identically named Reading Lists without changing the other', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Same Name First ${suffix}`
    const secondTitle = `Same Name Second ${suffix}`
    const replacementTitle = `Same Name Replacement ${suffix}`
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
    const replacement = await createThread(page, {
      title: replacementTitle,
      issues_remaining: 1,
      total_issues: 1,
    })
    const firstIssueId = await getFirstIssueId(page, first.id)
    const secondIssueId = await getFirstIssueId(page, second.id)
    const replacementIssueId = await getFirstIssueId(page, replacement.id)

    const planId = await createReadingPlan(page, `Same Name Plan ${suffix}`)
    const sharedName = `Same Name List ${suffix}`
    const firstListId = await createReadingList(
      page,
      sharedName,
      'first owned list',
      [firstIssueId],
    )
    const secondListId = await createReadingList(
      page,
      sharedName,
      'second owned list',
      [secondIssueId],
    )
    expect(firstListId).not.toBe(secondListId)

    // The ingested fixture source (fixtures/cbl-mirror) names these issues by
    // ComicVine id; the real v2 replacement preview resolves them.
    await confirmComicVineIssue(page, replacementIssueId, 99600201)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    const select = page.getByLabel('Custom CBL', { exact: true })
    await expect(select).toBeVisible()
    await select.selectOption(String(firstListId))

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('E2E Replace Review Same Name')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /E2E Replace Review Same Name/ }).click()
    // The saved entry stays checked as a manual addition by default. Replace
    // this list's membership with only the CBL source, exactly as reviewed.
    await dropSavedEntryAndConfirm(page, firstIssueId)
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')

    const replacedFirst = await getReadingList(page, firstListId)
    const untouchedSecond = await getReadingList(page, secondListId)
    expect(replacedFirst.entries.map((entry) => entry.issue_id)).toEqual([replacementIssueId])
    expect(untouchedSecond.entries.map((entry) => entry.issue_id)).toEqual([secondIssueId])
    expect(untouchedSecond.name).toBe(sharedName)
    expect(planId).toBeGreaterThan(0)

    // Reopening the review targets the same owned list and shows the membership
    // that was actually saved. Canceling must not write again.
    const review = page.getByTestId('cbl-replace-review')
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('E2E Replace Review Same Name')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /E2E Replace Review Same Name/ }).click()
    await expect(review).toContainText(`Reading List #${firstListId}`)
    await expect(review.getByTestId(`before-${replacementIssueId}`)).toBeVisible()
    await page.getByTestId('cancel-replace').click()
    expect((await getReadingList(page, firstListId)).entries.map((entry) => entry.issue_id)).toEqual([
      replacementIssueId,
    ])
  })

  test('cancel and stale confirmation leave the owned list untouched', async ({
    authenticatedPage, allowExpectedBrowserFailures,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Stale First ${suffix}`
    const secondTitle = `Stale Second ${suffix}`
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

    await createReadingPlan(page, `Stale Plan ${suffix}`)
    const listId = await createReadingList(
      page,
      `Stale List ${suffix}`,
      'cancel and stale target',
      [firstIssueId, secondIssueId],
    )

    // The ingested fixture source (fixtures/cbl-mirror) names these issues by
    // ComicVine id; the real v2 replacement preview resolves them.
    await confirmComicVineIssue(page, firstIssueId, 99600301)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('E2E Replace Review Stale')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /E2E Replace Review Stale/ }).click()
    await page.getByTestId('cancel-replace').click()
    await expect(page.getByTestId('cbl-replace-review')).not.toBeVisible()
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
      secondIssueId,
    ])

    // Another save changes the list version while the review is open.
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('E2E Replace Review Stale')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /E2E Replace Review Stale/ }).click()
    await expect(page.getByTestId('confirm-replace')).toBeEnabled()
    const headers = await authHeaders(page)
    const changeRequest = {
      name: `Stale List ${suffix}`,
      description: 'cancel and stale target',
      mode: 'strict',
      issue_ids: [firstIssueId],
      entry_intents: { [firstIssueId]: { gate: 'none', skipped: false } },
      checkpoint_issue_ids: [],
    }
    const previewChange = await page.request.put(`/api/v2/reading-lists/${listId}`, {
      headers, data: changeRequest,
    })
    expect(previewChange.status(), await previewChange.text()).toBe(409)
    // SAFETY: the server's named predecessor changes are reviewed before resubmission.
    const confirmation = await previewChange.json() as {
      detail: { code: string; predecessor_changes: ReadingListPredecessorChange[] }
    }
    expect(confirmation.detail.code).toBe('reading_list_predecessor_confirmation_required')
    expect(confirmation.detail.predecessor_changes).toHaveLength(1)
    expect(confirmation.detail.predecessor_changes[0]).toMatchObject({
      issue_id: secondIssueId, before_issue_ids: [firstIssueId], after_issue_ids: [],
    })
    const changed = await page.request.put(`/api/v2/reading-lists/${listId}`, {
      headers,
      data: { ...changeRequest, confirmed_predecessor_changes: confirmation.detail.predecessor_changes },
    })
    expect(changed.ok(), await changed.text()).toBeTruthy()

    // The stale commit is rejected with a 409 by design.
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'status of 409 (Conflict)' },
      { category: 'console', message: 'AxiosError: Request failed with status code 409' },
    )
    await page.getByTestId('confirm-replace').click()

    await expect(builder.getByRole('alert')).toContainText('changed after you reviewed it')
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
    ])
  })

  test('Undo after a new rating restores membership without changing history or ratings', async ({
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

    await createReadingPlan(page, `Rated Plan ${suffix}`)
    const listId = await createReadingList(
      page,
      `Rated List ${suffix}`,
      'undo keeps rating',
      [ratedIssueId, manualIssueId],
      'loose',
    )

    // The ingested fixture source (fixtures/cbl-mirror) names these issues by
    // ComicVine id; the real v2 replacement preview resolves them.
    await confirmComicVineIssue(page, ratedIssueId, 99600401)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('E2E Replace Review Rated')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /E2E Replace Review Rated/ }).click()
    await dropSavedEntryAndConfirm(page, manualIssueId)
    await page.getByTestId('confirm-replace').click()
    await expect(
      builder.getByRole('list', { name: 'Custom CBL ordered issues' }),
    ).not.toContainText(manualTitle)

    // Rate AFTER the replacement commits, so Undo runs against a rating and
    // read history that did not exist when the replacement was made.
    await offerThreadAsPending(page, rated.id)
    const rating = await page.request.patch(`/api/v2/issues/${ratedIssueId}`, {
      headers,
      data: { status: 'read', rating: 4.5, idempotency_key: `test-cbl-${ratedIssueId}-${Date.now()}`, source: 'direct' },
    })
    expect(rating.ok(), await rating.text()).toBeTruthy()
    expect(await getLastRating(page, rated.id)).toBe(4.5)
    const sessionsBeforeUndo = await getReadingSessions(page)
    const readStateBeforeUndo = await getIssueReadState(page, rated.id, ratedIssueId)
    expect(readStateBeforeUndo.status).toBe('read')
    expect(readStateBeforeUndo.read_at).not.toBeNull()

    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(builder.getByRole('status')).toContainText('Read history and ratings were not changed')
    await expect(
      builder.getByRole('list', { name: 'Custom CBL ordered issues' }),
    ).toContainText(manualTitle)

    // The post-commit rating, the ReadingSession history it created, and the
    // issue's read state are all exactly as they were before Undo.
    expect(await getLastRating(page, rated.id)).toBe(4.5)
    expect(await getReadingSessions(page)).toEqual(sessionsBeforeUndo)
    expect(await getIssueReadState(page, rated.id, ratedIssueId)).toEqual(readStateBeforeUndo)
  })

  test('saved overlap choice survives replacement and drives Roll blocking', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const suffix = Date.now()
    const firstTitle = `Overlap First ${suffix}`
    const secondTitle = `Overlap Second ${suffix}`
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

    const planId = await createReadingPlan(page, `Overlap Plan ${suffix}`)
    const listId = await createReadingList(
      page,
      `Overlap List ${suffix}`,
      'saved overlap parity with Roll',
      [firstIssueId, secondIssueId],
      'strict',
    )

    // The ingested fixture source (fixtures/cbl-mirror) names these issues by
    // ComicVine id; the real v2 replacement preview resolves them. Seed each
    // thread's series volume so Roll evaluates overlap choices by volume.
    await confirmComicVineIssue(page, secondIssueId, 99600501)
    await confirmComicVineIssue(page, firstIssueId, 99600502)
    seedThreadSeriesVolume(first.id, '996005020')
    seedThreadSeriesVolume(second.id, '996005010')

    // Strict order alone blocks the second entry...
    await applyReadingList(page, listId, planId)
    expect(await isThreadBlocked(page, second.id)).toBe(true)

    // ...until the saved overlap choice "second before first" is stored and
    // the list is applied again: the same choice Roll must honor.
    const saved = await saveOverlapDecision(
      page,
      listId,
      'comicvine:996005010',
      'comicvine:996005020',
    )
    expect(saved.decisions).toContainEqual(
      expect.objectContaining({
        continuing_volume_id: 'comicvine:996005010',
        waiting_volume_id: 'comicvine:996005020',
      }),
    )
    await applyReadingList(page, listId, planId)
    expect(await isThreadBlocked(page, second.id)).toBe(false)

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    await page.getByLabel('Custom CBL', { exact: true }).selectOption(String(listId))

    const previewResponse = page.waitForResponse(
      (response) =>
        response.request().method() === 'POST' && response.url().includes('/replacements:preview'),
    )
    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('E2E Replace Review Overlap')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /E2E Replace Review Overlap/ }).click()

    // The replacement preview itself carries the saved overlap choice.
    // SAFETY: the test reads only overlap_decisions from the preview response.
    const preview = (await (await previewResponse).json()) as { overlap_decisions: unknown[] }
    expect(preview.overlap_decisions).toHaveLength(1)

    const impact = page.getByTestId('cbl-replace-graph-impact')
    await expect(impact).toContainText('1 gain a wait')
    await expect(impact).toContainText('1 lose every wait')
    // The review's graph impact is the reader's confirmation of the wait
    // changes; Confirm replace commits them without a second prompt.
    await page.getByTestId('confirm-replace').click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')

    // The UI commit sends no overlap payload, so the server keeps the saved
    // choice verbatim through the replacement.
    expect((await getOverlapDecisions(page, listId)).decisions).toEqual(saved.decisions)

    await builder.getByRole('button', { name: 'Apply to this Reading Plan' }).click()
    await expect(builder.getByRole('status')).toContainText('Applied to Reading Plan')

    expect(await isThreadBlocked(page, first.id)).toBe(true)
    expect(await isThreadBlocked(page, second.id)).toBe(false)

    // Undo restores the reviewed list membership and order only.
    await builder.getByRole('button', { name: 'Undo last save' }).click()
    await expect(builder.getByRole('status')).toContainText(
      'Read history and ratings were not changed',
    )
    const restored = await getReadingList(page, listId)
    expect(restored.entries.map((entry) => entry.issue_id)).toEqual([firstIssueId, secondIssueId])

    // Undo also restores the saved overlap choice with the list (as a fresh
    // row carrying the same volumes), and applying the restored order makes
    // Roll free the second entry again — the same saved choice drives Roll
    // before, during, and after the replacement.
    const restoredDecisions = (await getOverlapDecisions(page, listId)).decisions
    expect(
      restoredDecisions.map(({ continuing_volume_id, waiting_volume_id }) => ({
        continuing_volume_id,
        waiting_volume_id,
      })),
    ).toEqual(
      saved.decisions.map(({ continuing_volume_id, waiting_volume_id }) => ({
        continuing_volume_id,
        waiting_volume_id,
      })),
    )
    await applyReadingList(page, listId, planId)
    expect(await isThreadBlocked(page, second.id)).toBe(false)
    expect(await isThreadBlocked(page, first.id)).toBe(false)
  })
})
