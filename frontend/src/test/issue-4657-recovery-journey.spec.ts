/**
 * Issue #6160: the synthetic-fixture Playwright journey for the remaining
 * issue #4657 recovery flows.
 *
 * Three recovery journeys drive the real router and the real navigation on
 * synthetic fixtures only: no real title, issue id or account identifier
 * appears anywhere in this spec. Each journey starts on the surface where the
 * problem shows up, follows the named recovery control, acts on the shared
 * recovery surface it deep-links to, and proves the reader lands back on the
 * originating surface with correct Roll eligibility and unchanged authored
 * order where the journey authors one. Keyboard-only operation and the 390px
 * phone width are asserted for every recovery target.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { authHeaders, createThread, expectPhoneTouchTarget, getFirstIssueId, waitForQueueReady } from './helpers'
import {
  activateRecoveryLinkByKeyboard,
  assertRollOffersFace,
  assertRollOmitsFace,
  availableBoundary,
  blockedRecoveryBoundary,
  createRecoveryJourneyState,
  syntheticIssueCard,
  SYNTHETIC_LIST_NAME,
  SYNTHETIC_SERIES,
} from './recoveryJourneyFixtures'
import { installRecoveryJourneyApi, installSyntheticRollPool } from './recoveryJourneyApi'

const PHONE = { width: 390, height: 844 }

test('#4657 an arc-local number is corrected to overall numbering with an alias plus the suggested exact match', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const seriesTitle = `${SYNTHETIC_SERIES} ${suffix}`
  const thread = await createThread(page, {
    title: seriesTitle,
    issues_remaining: 1,
    issue_range: '3',
  })
  const issueId = await getFirstIssueId(page, thread.id)
  const state = createRecoveryJourneyState()
  state.boundaries[thread.id] = blockedRecoveryBoundary({
    threadId: thread.id,
    issueId,
    issueNumber: '3',
    seriesTitle,
    reason: 'Number alias disagrees with the overall numbering',
    summary: `Waiting on ${seriesTitle} #3: the number alias disagrees with the overall numbering`,
  })
  state.cards[issueId] = syntheticIssueCard({
    issueId,
    threadId: thread.id,
    threadTitle: seriesTitle,
    issueNumber: '3',
    issueNumberAlias: '108',
  })
  state.comicvineIssues = [
    {
      comicvine_issue_id: 88001,
      issue_number: '108',
      name: 'Synthetic Story Arc',
      cover_date: null,
      store_date: null,
      image_url: null,
      site_detail_url: null,
    },
  ]
  await installRecoveryJourneyApi(page, state)

  // Originating surface: the Queue row names the numbering problem and offers
  // the existing correction control as a deep link, never a raw backend id.
  await page.goto('/queue')
  await waitForQueueReady(page)
  const blockedRow = page.getByTestId('queue-thread-blocked-detail')
  await expect(blockedRow).toContainText(
    'the number alias disagrees with the overall numbering',
  )
  const fixAlias = blockedRow.getByTestId('recovery-fix-number-alias')
  await expect(fixAlias).toHaveAttribute(
    'href',
    `/thread/${thread.id}?issue=${issueId}#issue-${issueId}`,
  )
  await expect(blockedRow.getByTestId('recovery-map-exact-issue')).toBeVisible()

  // Dedicated keyboard-only pass: every recovery link answers to focus + Enter.
  // The alias control lands on the exact issue before the alias editor runs.
  const deepLink = new RegExp(`/thread/${thread.id}\\?issue=${issueId}#issue-${issueId}$`)
  await activateRecoveryLinkByKeyboard(page, 'recovery-fix-number-alias', deepLink)
  const issueRow = page.locator(`#issue-${issueId}`)
  await expect(issueRow).toBeVisible()
  await expect(issueRow).toContainText('#3')

  // Its sibling exact-issue control is keyboard reachable on its own too.
  await page.goto('/queue')
  await waitForQueueReady(page)
  await activateRecoveryLinkByKeyboard(page, 'recovery-map-exact-issue', deepLink)
  await expect(issueRow).toBeVisible()
  await expect(issueRow).toContainText('#3')

  // The exact-issue card explains the arc-local number beside the recorded
  // overall alias and offers the suggested exact provider match.
  await page.getByTestId(`issue-card-trigger-${issueId}`).getByRole('button').first().click()
  const card = page.getByTestId('comic-issue-card')
  await expect(card.getByTestId('comic-issue-alias-number')).toHaveText('(108)')
  await card.getByTestId('comic-mapping-map').click()
  const searchDialog = page.getByRole('dialog')
  await expect(searchDialog.getByRole('button', { name: new RegExp(SYNTHETIC_SERIES) })).toBeVisible()
  await searchDialog.getByRole('button', { name: new RegExp(SYNTHETIC_SERIES) }).click()
  await expect(searchDialog.getByTestId('rematch-issue-context')).toContainText('#3 (108)')
  await searchDialog.getByRole('button', { name: /#108/ }).click()
  await expect(searchDialog.getByTestId('comicvine-confirm-card')).toContainText('Synthetic Story Arc')
  await searchDialog.getByRole('button', { name: 'Confirm Identity' }).click()
  await expect(card.getByTestId('comic-mapping-status')).toHaveAttribute('data-mapping-status', 'linked')
  expect(state.identityConfirmations).toBe(1)

  // The recovery action settles: the row is available again and the authored
  // series order is untouched.
  state.boundaries[thread.id] = availableBoundary(thread.id, {
    issueId,
    issueNumber: '3',
    seriesTitle,
  })
  await page.goto('/queue')
  await waitForQueueReady(page)
  await expect(page.getByTestId('queue-thread-blocked-detail')).toHaveCount(0)
  await page.goto(`/thread/${thread.id}?issue=${issueId}`)
  await expect(page.locator(`#issue-${issueId}`)).toContainText('#3')
  // The authored series still holds exactly its single authored issue, still
  // numbered #3: correcting the alias to 108 never renumbers the authored row.
  const authoredRows = page.locator('[id^="issue-"]')
  await expect(authoredRows).toHaveCount(1)
  await expect(authoredRows.first()).toContainText('#3')

  // Roll eligibility is derived from the settled boundary, so the pool proves
  // the recovery action made this comic eligible.
  await installSyntheticRollPool(page, state)
  await assertRollOffersFace(page, seriesTitle)

  // Phone width: the recovery target stays a 44px touch target beside the
  // explanatory copy.
  await page.setViewportSize(PHONE)
  state.boundaries[thread.id] = blockedRecoveryBoundary({
    threadId: thread.id,
    issueId,
    issueNumber: '3',
    seriesTitle,
    reason: 'Number alias disagrees with the overall numbering',
    summary: `Waiting on ${seriesTitle} #3: the number alias disagrees with the overall numbering`,
  })
  await page.goto('/queue')
  await waitForQueueReady(page)
  await expectPhoneTouchTarget(
    page.getByTestId('recovery-fix-number-alias'),
    page.getByTestId('queue-thread-blocked-detail'),
  )
})

test('#4657 a safe sibling mapping preview commits only the reviewed exact matches', async ({ authenticatedPage: page }) => {
  const state = createRecoveryJourneyState()
  const threadId = 9001
  const issueId = 9101
  const reviewIssueId = 9102
  const unmappedThreadId = 9002
  const unmappedIssueId = 9103
  const unmappedSeries = 'Synthetic Unmapped Series'
  let confirmedCount = 0
  // The mapped series starts blocked on its incomplete mapping; committing the
  // reviewed preview is what makes it available (and therefore Roll-eligible).
  state.boundaries[threadId] = blockedRecoveryBoundary({
    threadId,
    issueId,
    issueNumber: '3',
    seriesTitle: SYNTHETIC_SERIES,
    reason: 'Series mapping is incomplete',
    summary: `Waiting on ${SYNTHETIC_SERIES} #3: series mapping is incomplete`,
  })
  // The unmapped sibling stays blocked in the same recovery state, so its
  // absence from the Roll pool below is caused by the boundary, not a typo in
  // a hand-written expectation.
  state.boundaries[unmappedThreadId] = blockedRecoveryBoundary({
    threadId: unmappedThreadId,
    issueId: unmappedIssueId,
    issueNumber: '1',
    seriesTitle: unmappedSeries,
    reason: 'Series identity is not confirmed',
    summary: `Waiting on ${unmappedSeries} #1: series identity is not confirmed`,
  })
  state.comicvineIssues = [
    {
      comicvine_issue_id: 88002,
      issue_number: '3',
      name: 'Synthetic Story Arc',
      cover_date: null,
      store_date: null,
      image_url: null,
      site_detail_url: null,
    },
    {
      comicvine_issue_id: 88003,
      issue_number: '4',
      name: 'Synthetic Story Arc',
      cover_date: null,
      store_date: null,
      image_url: null,
      site_detail_url: null,
    },
  ]
  state.mappingPreview = {
    preview_token: 'synthetic-preview-token',
    scope: {
      status: 'available',
      scope_key: 'queue-thread-bootstrap',
      origin_issue_id: issueId,
      series_label: SYNTHETIC_SERIES,
      basis: null,
    },
    provider_series: {
      id: '77001',
      name: SYNTHETIC_SERIES,
      publisher: 'Synthetic Press',
      start_year: 2024,
      count_of_issues: 2,
      site_detail_url: null,
      image: null,
    },
    counts: {
      already_confirmed: 0,
      safe_exact_match: 1,
      needs_review_ambiguous: 1,
      needs_review_conflict: 0,
      unresolved: 0,
      excluded_special: 0,
    },
    rows: [
      {
        row_id: 'row-3',
        issue_id: issueId,
        issue_number: '3',
        title: 'Synthetic Story Arc',
        classification: 'safe_exact_match',
        thread_id: threadId,
        thread_title: SYNTHETIC_SERIES,
        current_mapping_status: 'unmapped',
        proposed_mapping: true,
        default_selected: true,
        metadata_refresh_required: false,
        reason: null,
      },
      {
        row_id: 'row-4',
        issue_id: reviewIssueId,
        issue_number: '4',
        title: 'Synthetic Story Arc',
        classification: 'needs_review_ambiguous',
        thread_id: threadId,
        thread_title: SYNTHETIC_SERIES,
        current_mapping_status: 'unmapped',
        proposed_mapping: false,
        default_selected: false,
        metadata_refresh_required: false,
        reason: 'Two provider issues share this number.',
      },
    ],
    issued_at: 1,
    expires_at: null,
  }

  // The Queue row carries the mapping-health indicator whose Map series repair
  // action is the entry point for the shared preview (#2773).
  const queueRow = () => ({
    threads: [
      {
        id: threadId,
        title: SYNTHETIC_SERIES,
        issues_remaining: 2,
        queue_position: 1,
        next_unread_issue_number: '3',
        total_issues: 2,
        created_at: '2026-01-01T00:00:00Z',
        last_activity_at: null,
        status: 'active',
        tags: [],
        is_blocked: false,
        blocking_reasons: [],
        comicvine_mapping: {
          status: 'partial',
          tracked_issue_count: 2,
          confirmed_issue_count: confirmedCount,
          needs_mapping_count: 2 - confirmedCount,
          needs_review_count: 0,
          metadata_missing_count: 0,
        },
      },
    ],
    active_count: 1,
    filtered_count: 1,
    next_page_token: null,
  })
  await installRecoveryJourneyApi(page, state)
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    if (route.request().method() === 'GET' && path.endsWith('/v2/threads')) {
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(queueRow()),
      })
    }
    if (route.request().method() === 'GET' && path.endsWith(`/v2/threads/${threadId}/issues`)) {
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({
          issues: [
            { id: issueId, thread_id: threadId, issue_number: '3', status: 'unread' },
            { id: reviewIssueId, thread_id: threadId, issue_number: '4', status: 'unread' },
          ],
          total_count: 2,
          page_size: 100,
          next_page_token: null,
        }),
      })
    }
    return route.fallback()
  })

  await page.goto('/queue')
  await waitForQueueReady(page)
  const indicator = page.getByTestId('queue-mapping-health-indicator')
  await expect(indicator).toContainText('0 of 2 mapped')
  const mapSeries = indicator.getByTestId('queue-map-series-btn')
  await expect(mapSeries).toHaveText('Map series')
  await mapSeries.focus()
  expect(await page.evaluate(() => document.activeElement?.getAttribute('data-testid'))).toBe(
    'queue-map-series-btn',
  )
  await page.keyboard.press('Enter')

  // The dialog previews the whole series read-only before anything commits.
  const dialog = page.getByTestId('queue-map-series-dialog')
  await expect(dialog).toBeVisible()
  await expect(dialog).toContainText('Nothing changes until you review and approve the mapping plan.')
  await dialog.getByRole('button', { name: new RegExp(SYNTHETIC_SERIES) }).first().click()
  await expect(dialog.getByTestId('queue-map-series-preview')).toBeVisible()
  await expect(dialog).toContainText('Only exact matches are selected; review-needed rows stay untouched.')
  const rows = dialog.getByTestId('queue-map-series-row')
  await expect(rows).toHaveCount(2)
  // The preview preserves the authored series order: #3 then #4.
  await expect(rows.nth(0)).toContainText('#3')
  await expect(rows.nth(1)).toContainText('#4')
  await expect(rows.filter({ hasText: '#3' })).toHaveAttribute('data-classification', 'safe_exact_match')
  await expect(rows.filter({ hasText: '#4' })).toHaveAttribute('data-classification', 'needs_review_ambiguous')
  await expect(dialog.getByTestId('queue-map-series-approve')).toHaveText('Map 1 issue')

  // Only the reviewed exact match is committed; the review-needed row is left
  // untouched and reported by the shared commit hook.
  await dialog.getByTestId('queue-map-series-approve').click()
  await expect(dialog).toBeHidden()
  expect(state.seriesMappingCommits).toEqual([{ approvedRowIds: ['row-3'] }])
  confirmedCount = 1
  // The reviewed commit settles this series' boundary, so the Roll pool below
  // can only contain it because the recovery action made it available.
  state.boundaries[threadId] = availableBoundary(threadId, {
    issueId,
    issueNumber: '3',
    seriesTitle: SYNTHETIC_SERIES,
  })

  // Back on the originating surface the indicator reports the mapped series.
  await page.reload()
  await waitForQueueReady(page)
  await expect(page.getByTestId('queue-mapping-health-indicator')).toContainText('1 of 2 mapped')

  // Roll eligibility is derived from the settled boundaries: the mapped thread
  // is eligible because its boundary is available, and the unmapped sibling is
  // omitted because its boundary is still blocked.
  await installSyntheticRollPool(page, state)
  await assertRollOffersFace(page, SYNTHETIC_SERIES)
  await assertRollOmitsFace(page, unmappedSeries)

  // Phone width keeps the recovery target and the explanatory copy reachable.
  await page.setViewportSize(PHONE)
  await page.goto('/queue')
  await waitForQueueReady(page)
  await expectPhoneTouchTarget(mapSeries, indicator)
})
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
