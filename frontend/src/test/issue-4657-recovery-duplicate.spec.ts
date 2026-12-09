/**
 * Issue #6160: the synthetic-fixture Playwright journey for the duplicate
 * recovery flow.
 *
 * The journey drives the real router and the real navigation on synthetic
 * fixtures only: no real title, issue id or account identifier appears
 * anywhere in this spec. It starts on the Queue where the duplicate shows up,
 * follows the named recovery control, acts on the shared reconciliation
 * surface it deep-links to, and proves the reader lands back on the
 * originating surface with correct Roll eligibility and unchanged authored
 * order. Keyboard-only operation and the 390px phone width are asserted for
 * the recovery target.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { authHeaders, createThread, expectPhoneTouchTarget, waitForQueueReady } from './helpers'
import {
  activateRecoveryLinkByKeyboard,
  assertRollOffersFace,
  availableBoundary,
  blockedRecoveryBoundary,
  createRecoveryJourneyState,
  syntheticIssueCard,
  SYNTHETIC_SERIES,
} from './recoveryJourneyFixtures'
import { installRecoveryJourneyApi, installSyntheticRollPool } from './recoveryJourneyApi'

const PHONE = { width: 390, height: 844 }

test('#4657 a duplicate group is resolved by reviewed choice and the row returns to the Queue', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const seriesTitle = `${SYNTHETIC_SERIES} ${suffix}`
  const thread = await createThread(page, {
    title: seriesTitle,
    issues_remaining: 2,
    issue_range: '3-4',
  })
  const headers = await authHeaders(page)
  const issuesResponse = await page.request.get(`/api/v2/threads/${thread.id}/issues`, { headers })
  // SAFETY: the thread issues endpoint returns a validated issues array envelope; only its rows are read here.
  const issues = (await issuesResponse.json()).issues as Array<{ id: number }>
  const [canonical, duplicate] = issues
  const evidence = (issue: { id: number }, issueNumber: string) => ({
    issue_id: issue.id,
    thread_id: thread.id,
    thread_title: seriesTitle,
    issue_number: issueNumber,
    status: 'unread',
    read_at: null,
    created_at: '2026-01-01T00:00:00Z',
    merged_into_issue_id: null,
    comicvine_issue_id: '88004',
    comicvine_volume_id: 77001,
    comicvine_issue_number: '3',
    comicvine_story_number: null,
    rating_events: [],
    read_events: [],
    list_memberships: [],
    is_synthetic_placeholder_read: false,
  })
  const state = createRecoveryJourneyState()
  state.boundaries[thread.id] = blockedRecoveryBoundary({
    threadId: thread.id,
    issueId: canonical.id,
    issueNumber: '3',
    seriesTitle,
    reason: 'Potential duplicate issue detected',
    summary: `Waiting on ${seriesTitle} #3: a possible duplicate issue was detected`,
  })
  state.cards[canonical.id] = syntheticIssueCard({
    issueId: canonical.id,
    threadId: thread.id,
    threadTitle: seriesTitle,
    issueNumber: '3',
  })
  state.duplicateGroups = [
    {
      group_key: 'group-9001',
      confidence: 'high',
      reason: 'The same provider issue is recorded twice',
      evidence: [evidence(canonical, '3'), evidence(duplicate, '4')],
      suggested_canonical_issue_id: canonical.id,
      suggested_duplicate_issue_ids: [duplicate.id],
    },
  ]
  state.duplicatePreview = {
    canonical_issue_id: canonical.id,
    duplicate_issue_ids: [duplicate.id],
    canonical: evidence(canonical, '3'),
    duplicates: [evidence(duplicate, '4')],
    actions: [
      {
        kind: 'merge_read_events',
        description: `Move the read history of ${seriesTitle} #4 into ${seriesTitle} #3.`,
        safe: true,
        requires_decision: false,
        decision_key: null,
      },
      {
        kind: 'alias',
        description: `${seriesTitle} #4 also matches the same provider issue.`,
        safe: false,
        requires_decision: true,
        decision_key: 'alias-108',
      },
    ],
    warnings: ['One read event will move to the canonical issue.'],
    can_apply: false,
    preview_token: 'synthetic-duplicate-token',
  }
  await installRecoveryJourneyApi(page, state)

  // Originating surface: the Queue row names the duplicate and deep-links to
  // the existing reconciliation surface.
  await page.goto('/queue')
  await waitForQueueReady(page)
  const blockedRow = page.getByTestId('queue-thread-blocked-detail')
  await expect(blockedRow).toContainText('a possible duplicate issue was detected')
  await activateRecoveryLinkByKeyboard(page, 'recovery-resolve-duplicate', /\/duplicate-reconciliation$/)

  // The reconciliation surface detects, previews and resolves on review.
  await expect(page.getByRole('heading', { name: 'Duplicate Comic Reconciliation' })).toBeVisible()
  await page.getByRole('button', { name: /The same provider issue is recorded twice/ }).click()
  await expect(page.getByRole('heading', { name: 'Resolve duplicate' })).toBeVisible()
  await page.getByRole('button', { name: 'Preview resolution' }).click()
  await expect(page.getByText('One read event will move to the canonical issue.')).toBeVisible()
  await expect(page.getByText('Choose how to resolve each flagged alias')).toBeVisible()
  await page.getByRole('button', { name: 'Safe link (merge)' }).click()
  const apply = page.getByRole('button', { name: 'Apply reconciliation' })
  await expect(apply).toBeEnabled()
  await apply.click()
  await expect(page.getByText('Reconciled. Undo ID: 777')).toBeVisible()
  expect(state.duplicateApplies).toBe(1)

  // Back on the originating surface the duplicate row is settled, and Roll
  // eligibility derived from the settled boundary agrees with the canonical
  // issue.
  state.boundaries[thread.id] = availableBoundary(thread.id, {
    issueId: canonical.id,
    issueNumber: '3',
    seriesTitle,
  })
  await page.goto('/queue')
  await waitForQueueReady(page)
  await expect(page.getByTestId('queue-thread-blocked-detail')).toHaveCount(0)
  // The authored series order survives the reviewed duplicate resolution: the
  // canonical #3 still precedes #4 in the thread the reader came from.
  await page.goto(`/thread/${thread.id}?issue=${canonical.id}`)
  const authoredRows = page.locator('[id^="issue-"]')
  await expect(authoredRows).toHaveCount(2)
  await expect(authoredRows.nth(0)).toContainText('#3')
  await expect(authoredRows.nth(1)).toContainText('#4')
  await installSyntheticRollPool(page, state)
  await assertRollOffersFace(page, seriesTitle)

  // Phone width keeps the recovery target and the reviewed-choice controls
  // reachable beside the explanatory copy.
  await page.setViewportSize(PHONE)
  state.boundaries[thread.id] = blockedRecoveryBoundary({
    threadId: thread.id,
    issueId: canonical.id,
    issueNumber: '3',
    seriesTitle,
    reason: 'Potential duplicate issue detected',
    summary: `Waiting on ${seriesTitle} #3: a possible duplicate issue was detected`,
  })
  await page.goto('/queue')
  await waitForQueueReady(page)
  await expectPhoneTouchTarget(
    page.getByTestId('recovery-resolve-duplicate'),
    page.getByTestId('queue-thread-blocked-detail'),
  )
  await activateRecoveryLinkByKeyboard(page, 'recovery-resolve-duplicate', /\/duplicate-reconciliation$/)
  // The reconciliation surface detects, previews and resolves on review.
  await expect(page.getByRole('heading', { name: 'Duplicate Comic Reconciliation' })).toBeVisible()
  await page.getByRole('button', { name: /The same provider issue is recorded twice/ }).click()
  await expect(page.getByRole('heading', { name: 'Resolve duplicate' })).toBeVisible()
  await expectPhoneTouchTarget(
    page.getByRole('button', { name: 'Preview resolution' }),
    page.getByRole('heading', { name: 'Duplicate Comic Reconciliation' }),
  )
})
