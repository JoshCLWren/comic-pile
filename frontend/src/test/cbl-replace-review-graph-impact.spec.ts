import { test, expect } from './fixtures'
import { createThread } from './helpers'
import {
  catalogPage,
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

/**
 * #4027/#6093: after a committed strict-list replacement is applied to the
 * Reading Plan, the replace review graph impact must agree with Roll blocking,
 * and Undoing the confirmed reorder must re-ask for the same explicit
 * confirmation instead of failing.
 */
test.describe('CBL replacement review graph impact', () => {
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
