import { test, expect } from './fixtures'
import type { ReadingListPredecessorChange } from '../services/api-custom-cbl'
import { createThread } from './helpers'
import { dropSavedEntryAndConfirm, offerThreadAsPending } from './pendingOffer'
import {
  catalogPage,
  authHeaders,
  getFirstIssueId,
  createReadingPlan,
  createReadingList,
  getReadingList,
  applyReadingList,
  isThreadBlocked,
  previewBody,
  mockReplacementPreview,
  mockReplacementCommit,
  mockReplacementUndo,
  mockReplacementSnapshotLatest,
} from './cblReplaceReviewSupport'
import type { PreviewEntry } from './cblReplaceReviewSupport'

/**
 * #4027: the replace review is reachable from the Reading List editor, shows
 * exact before/after IDs plus manual extras and graph impact, replaces only the
 * selected list, and Undo restores list membership without touching history.
 */
test.describe('CBL replacement review', () => {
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
    const listId = Number(await page.getByLabel('Custom CBL', { exact: true }).inputValue())
    expect(listId).toBeGreaterThan(0)

    const entries: PreviewEntry[] = [
      {
        cbl_position: 0,
        cbl_entry_id: 1,
        series_name: firstTitle,
        issue_number: '1',
        series_group_id: `first-${suffix}`,
        adoption_class: 'existing',
        adoption_decision: 'included_existing',
        adopted: true,
        resolved_issue_id: firstIssueId,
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
    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9001,
            name: 'Replace Review Source',
            source_path: `review-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 2,
            content_hash: 'review-hash',
            revision_sha: 'review-revision',
          },
        ]),
      }),
    )
    await page.route('**/api/v1/issue-identity/cbl/9001/adoption-preview', (route) =>
      route.fulfill({
        json: {
          source: {
            source_list_id: 9001,
            source_repository: 'shared/cbls',
            source_path: `review-${suffix}.cbl`,
            content_hash: 'review-hash',
            revision_sha: 'review-revision',
          },
          total_positions: entries.length,
          entries,
          summary: {
            reused_existing_count: 2,
            missing_would_create_count: 0,
            excluded_count: 0,
            unresolved_count: 0,
            awaiting_opt_in_count: 0,
            final_adopted_count: 2,
            final_adopted_order: [0, 1],
            reused_existing_positions: [0, 1],
            missing_would_create_positions: [],
            excluded_positions: [],
            unresolved_positions: [],
            awaiting_opt_in_positions: [],
          },
        },
      }),
    )

    // Mock the replacement preview and commit endpoints so the review panel
    // can render and the commit can succeed without requiring seeded CBL sources.
    const expectedUpdatedAt = new Date().toISOString()
    await mockReplacementPreview(page, listId, 9001, [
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
        issue_id: removedIssueId,
        position: 1,
        series_name: removedTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: false,
      },
      {
        issue_id: manualIssueId,
        position: 2,
        series_name: manualTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: true,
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
      {
        issue_id: manualIssueId,
        position: 1,
        series_name: manualTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: true,
      },
    ], {
      expectedUpdatedAt,
      contentHash: 'review-hash',
      revisionSha: 'review-revision',
      omittedManualIssueIds: [removedIssueId],
      overlapDecisions: {},
    })
    await mockReplacementCommit(page, listId, 9001, [firstIssueId, manualIssueId], [manualIssueId], {
      updatedAt: expectedUpdatedAt,
    })
    // Mock snapshot latest for Undo
    await mockReplacementSnapshotLatest(page, listId, 1, expectedUpdatedAt, 'Replace Review Source')
    await mockReplacementUndo(page, listId, 1, [firstIssueId, removedIssueId, manualIssueId], {
      updatedAt: expectedUpdatedAt,
    })

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Replace Review')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Replace Review Source/ }).click()

    const review = page.getByTestId('cbl-replace-review')
    await expect(review).toBeVisible()
    await expect(review.getByTestId(`before-${firstIssueId}`)).toContainText(`${firstIssueId}`)
    await expect(review.getByTestId(`after-${removedIssueId}`)).toContainText(`${removedIssueId}`)
    // Manual extras are preserved by default: the saved manual entry stays
    // checked unless the reader explicitly opts out of keeping it.
    await expect(review.getByTestId(`manual-${manualIssueId}`)).toBeVisible()
    await expect(review.getByTestId(`toggle-${manualIssueId}`)).toBeChecked()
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
    // Undo returns to the exact owned Reading List editor, not another list.
    await expect(page.getByLabel('Custom CBL', { exact: true })).toHaveValue(String(listId))
    await expect(builder.getByRole('heading', { name: 'Custom CBLs' })).toBeVisible()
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

    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9101,
            name: 'Same Name Source',
            source_path: `same-name-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 1,
            content_hash: 'same-name-hash',
            revision_sha: 'same-name-revision',
          },
        ]),
      }),
    )
    await page.route('**/api/v1/issue-identity/cbl/9101/adoption-preview', (route) =>
      route.fulfill({
        json: previewBody(9101, [
          {
            cbl_position: 0,
            cbl_entry_id: 1,
            series_name: replacementTitle,
            issue_number: '1',
            series_group_id: `same-name-replacement-${suffix}`,
            adoption_class: 'existing',
            adoption_decision: 'included_existing',
            adopted: true,
            resolved_issue_id: replacementIssueId,
            resolution_status: 'resolved_exact',
          },
        ]),
      }),
    )

    const builder = page.locator('section[aria-labelledby="custom-cbl-heading"]')
    await builder.getByRole('button', { name: 'Create or edit custom CBL' }).click()
    const select = page.getByLabel('Custom CBL', { exact: true })
    await expect(select).toBeVisible()
    await select.selectOption(String(firstListId))

    // Mock the replacement preview and commit endpoints
    const expectedUpdatedAt = new Date().toISOString()
    await mockReplacementPreview(page, firstListId, 9101, [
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
    ], [
      {
        issue_id: replacementIssueId,
        position: 0,
        series_name: replacementTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: false,
        manual: false,
      },
    ], {
      expectedUpdatedAt,
      contentHash: 'same-name-hash',
      revisionSha: 'same-name-revision',
      omittedManualIssueIds: [firstIssueId],
      overlapDecisions: {},
    })
    await mockReplacementCommit(page, firstListId, 9101, [replacementIssueId], [], {
      updatedAt: expectedUpdatedAt,
    })
    // Mock snapshot latest for potential Undo
    await mockReplacementSnapshotLatest(page, firstListId, 1, expectedUpdatedAt, 'Same Name Source')
    await mockReplacementUndo(page, firstListId, 1, [firstIssueId], {
      updatedAt: expectedUpdatedAt,
    })

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Same Name')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Same Name Source/ }).click()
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
    await page.getByLabel('Search global CBL sources').fill('Same Name')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Same Name Source/ }).click()
    await expect(review).toContainText(`Reading List #${firstListId}`)
    await expect(review.getByTestId(`before-${replacementIssueId}`)).toBeVisible()
    await page.getByTestId('cancel-replace').click()
    expect((await getReadingList(page, firstListId)).entries.map((entry) => entry.issue_id)).toEqual([
      replacementIssueId,
    ])
  })

  test('cancel and stale confirmation leave the owned list untouched', async ({
    authenticatedPage,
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

    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9201,
            name: 'Stale Source',
            source_path: `stale-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 1,
            content_hash: 'stale-hash',
            revision_sha: 'stale-revision',
          },
        ]),
      }),
    )
    await page.route('**/api/v1/issue-identity/cbl/9201/adoption-preview', (route) =>
      route.fulfill({
        json: previewBody(9201, [
          {
            cbl_position: 0,
            cbl_entry_id: 1,
            series_name: firstTitle,
            issue_number: '1',
            series_group_id: `stale-first-${suffix}`,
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

    // Mock the replacement preview endpoint for the first review (cancel test)
    const expectedUpdatedAt = new Date().toISOString()
    await mockReplacementPreview(page, listId, 9201, [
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
      contentHash: 'stale-hash',
      revisionSha: 'stale-revision',
      omittedManualIssueIds: [secondIssueId],
      overlapDecisions: {},
    })

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Stale')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Stale Source/ }).click()
    await page.getByTestId('cancel-replace').click()
    await expect(page.getByTestId('cbl-replace-review')).not.toBeVisible()
    expect((await getReadingList(page, listId)).entries.map((entry) => entry.issue_id)).toEqual([
      firstIssueId,
      secondIssueId,
    ])

    // Another save changes the list version while the review is open.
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

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Stale')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Stale Source/ }).click()
    await page.getByTestId('confirm-replace').click()

    await expect(builder.getByRole('alert')).toContainText('changed after you reviewed it')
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
    const sessionsBefore = await page.request.get('/api/v2/readingSessions?page_size=100', { headers })
    expect(sessionsBefore.ok(), await sessionsBefore.text()).toBeTruthy()
    // SAFETY: the test compares only the durable session count before/after Undo
    const sessionsBeforeBody = (await sessionsBefore.json()) as { reading_sessions?: unknown[]; next_page_token?: string }
    const sessionsBeforeCount = sessionsBeforeBody.reading_sessions?.length ?? 0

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

    // Mock the replacement preview and commit endpoints
    const expectedUpdatedAt = new Date().toISOString()
    await mockReplacementPreview(page, listId, 9301, [
      {
        issue_id: ratedIssueId,
        position: 0,
        series_name: ratedTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: false,
      },
      {
        issue_id: manualIssueId,
        position: 1,
        series_name: manualTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: true,
      },
    ], [
      {
        issue_id: ratedIssueId,
        position: 0,
        series_name: ratedTitle,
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
      contentHash: 'rated-hash',
      revisionSha: 'rated-revision',
      omittedManualIssueIds: [manualIssueId],
      overlapDecisions: {},
    })
    await mockReplacementCommit(page, listId, 9301, [ratedIssueId], [], {
      updatedAt: expectedUpdatedAt,
    })
    // Mock snapshot latest for Undo
    await mockReplacementSnapshotLatest(page, listId, 1, expectedUpdatedAt, 'Rated Source')
    await mockReplacementUndo(page, listId, 1, [ratedIssueId, manualIssueId], {
      updatedAt: expectedUpdatedAt,
    })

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
    const sessionsAfter = await page.request.get('/api/v2/readingSessions?page_size=100', { headers })
    expect(sessionsAfter.ok(), await sessionsAfter.text()).toBeTruthy()
    // SAFETY: the test compares only the durable session count before/after Undo
    const sessionsAfterBody = (await sessionsAfter.json()) as { reading_sessions?: unknown[]; next_page_token?: string }
    const sessionsAfterCount = sessionsAfterBody.reading_sessions?.length ?? 0
    expect(sessionsAfterCount).toBe(sessionsBeforeCount)
  })

  test('replacement graph impact agrees with Roll blocking after the list is applied', async ({
    authenticatedPage, allowExpectedBrowserFailures,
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
      'graph and roll agreement',
      [firstIssueId, secondIssueId],
      'strict',
    )
    await applyReadingList(page, listId, planId)
    expect(await isThreadBlocked(page, second.id)).toBe(true)

    await page.route('**/api/v2/cblSources*', (route) =>
      route.fulfill({
        json: catalogPage([
          {
            id: 9401,
            name: 'Overlap Source',
            source_path: `overlap-${suffix}.cbl`,
            source_repository: 'shared/cbls',
            declared_issue_count: 2,
            content_hash: 'overlap-hash',
            revision_sha: 'overlap-revision',
          },
        ]),
      }),
    )
    await page.route('**/api/v1/issue-identity/cbl/9401/adoption-preview', (route) =>
      route.fulfill({
        json: previewBody(9401, [
          {
            cbl_position: 0,
            cbl_entry_id: 1,
            series_name: secondTitle,
            issue_number: '1',
            series_group_id: `overlap-second-${suffix}`,
            adoption_class: 'existing',
            adoption_decision: 'included_existing',
            adopted: true,
            resolved_issue_id: secondIssueId,
            resolution_status: 'resolved_exact',
          },
          {
            cbl_position: 1,
            cbl_entry_id: 2,
            series_name: firstTitle,
            issue_number: '1',
            series_group_id: `overlap-first-${suffix}`,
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

    // Mock the replacement preview and commit endpoints
    const expectedUpdatedAt = new Date().toISOString()
    await mockReplacementPreview(page, listId, 9401, [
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
        issue_id: secondIssueId,
        position: 0,
        series_name: secondTitle,
        issue_number: '1',
        is_checkpoint: false,
        checkpoint_target_issue_ids: [],
        gate: 'none',
        skipped: false,
        saved: true,
        manual: false,
      },
      {
        issue_id: firstIssueId,
        position: 1,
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
      contentHash: 'overlap-hash',
      revisionSha: 'overlap-revision',
      omittedManualIssueIds: [],
      overlapDecisions: {},
    })
    await mockReplacementCommit(page, listId, 9401, [secondIssueId, firstIssueId], [], {
      updatedAt: expectedUpdatedAt,
    })
    // Mock snapshot latest for Undo
    await mockReplacementSnapshotLatest(page, listId, 1, expectedUpdatedAt, 'Overlap Source')
    await mockReplacementUndo(page, listId, 1, [firstIssueId, secondIssueId], {
      updatedAt: expectedUpdatedAt,
    })

    await builder.getByRole('button', { name: 'Replace using CBL' }).click()
    await page.getByLabel('Search global CBL sources').fill('Overlap')
    await page.getByRole('button', { name: 'Find CBLs' }).click()
    await page.getByRole('button', { name: /Overlap Source/ }).click()

    const impact = page.getByTestId('cbl-replace-graph-impact')
    await expect(impact).toContainText('1 gain a wait')
    await expect(impact).toContainText('1 lose every wait')
    // The two explicit confirmation dialogs intentionally originate from 409 responses.
    allowExpectedBrowserFailures.allow(
      { category: 'console', message: 'status of 409 (Conflict)' },
      { category: 'console', message: 'AxiosError: Request failed with status code 409' },
    )
    await page.getByTestId('confirm-replace').click()

    // Reversing a strict list re-changes stored waits, so the server demands
    // the same confirmation the preview warned about before it writes anything.
    const confirmDialog = page.getByRole('dialog', {
      name: 'Confirm replacement waiting changes',
    })
    await expect(confirmDialog).toBeVisible()
    await confirmDialog.getByRole('button', { name: 'Confirm and replace' }).click()
    await expect(builder.getByRole('status')).toContainText('Replaced this Reading List')

    await builder.getByRole('button', { name: 'Apply to this Reading Plan' }).click()
    await expect(builder.getByRole('status')).toContainText('Applied to Reading Plan')

    expect(await isThreadBlocked(page, first.id)).toBe(true)
    expect(await isThreadBlocked(page, second.id)).toBe(false)

    // Undoing a confirmed strict reorder re-changes the same stored waits, so
    // it must ask for the same explicit confirmation instead of failing.
    await builder.getByRole('button', { name: 'Undo last save' }).click()
    const undoDialog = page.getByRole('dialog', { name: 'Confirm undo waiting changes' })
    await expect(undoDialog).toBeVisible()
    await undoDialog.getByRole('button', { name: 'Confirm and restore' }).click()
    await expect(builder.getByRole('status')).toContainText(
      'Read history and ratings were not changed',
    )
    const restored = await getReadingList(page, listId)
    expect(restored.entries.map((entry) => entry.issue_id)).toEqual([firstIssueId, secondIssueId])
  })
})
