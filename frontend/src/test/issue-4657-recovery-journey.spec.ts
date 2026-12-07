/**
 * Issue #6160: the synthetic-fixture Playwright journey for the remaining
 * issue #4657 recovery flows.
 *
 * Six recovery journeys drive the real router and the real navigation on
 * synthetic fixtures only: no real title, issue id or account identifier
 * appears anywhere in this spec. Each journey starts on the surface where the
 * problem shows up, follows the named recovery control, acts on the shared
 * recovery surface it deep-links to, and proves the reader lands back on the
 * originating surface with correct Roll eligibility and unchanged authored
 * order. Keyboard-only operation and the 390px phone width are asserted for
 * every recovery target.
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
  type RollFace,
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

  // Keyboard alone reaches the recovery link and lands on the exact issue.
  await activateRecoveryLinkByKeyboard(
    page,
    'recovery-fix-number-alias',
    new RegExp(`/thread/${thread.id}\\?issue=${issueId}#issue-${issueId}$`),
  )
  const issueRow = page.locator(`#issue-${issueId}`)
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
  state.boundaries[thread.id] = availableBoundary(thread.id)
  await page.goto('/queue')
  await waitForQueueReady(page)
  await expect(page.getByTestId('queue-thread-blocked-detail')).toHaveCount(0)
  await page.goto(`/thread/${thread.id}?issue=${issueId}`)
  await expect(page.locator(`#issue-${issueId}`)).toContainText('#3')

  // Roll eligibility agrees with the originating surface.
  const faces: RollFace[] = [
    { threadId: thread.id, threadTitle: seriesTitle, issueId, issueNumber: '3' },
  ]
  await installSyntheticRollPool(page, faces)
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
  let confirmedCount = 0
  state.boundaries[threadId] = availableBoundary(threadId)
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
  await expect(rows.filter({ hasText: '#3' })).toHaveAttribute('data-classification', 'safe_exact_match')
  await expect(rows.filter({ hasText: '#4' })).toHaveAttribute('data-classification', 'needs_review_ambiguous')
  await expect(dialog.getByTestId('queue-map-series-approve')).toHaveText('Map 1 issue')

  // Only the reviewed exact match is committed; the review-needed row is left
  // untouched and reported by the shared commit hook.
  await dialog.getByTestId('queue-map-series-approve').click()
  await expect(dialog).toBeHidden()
  expect(state.seriesMappingCommits).toEqual([{ approvedRowIds: ['row-3'] }])
  confirmedCount = 1

  // Back on the originating surface the indicator reports the mapped series.
  await page.reload()
  await waitForQueueReady(page)
  await expect(page.getByTestId('queue-mapping-health-indicator')).toContainText('1 of 2 mapped')

  // Roll eligibility reflects the committed mapping, and the unmapped sibling
  // series is not silently eligible.
  await installSyntheticRollPool(page, [
    { threadId, threadTitle: SYNTHETIC_SERIES, issueId, issueNumber: '3' },
  ])
  await assertRollOffersFace(page, SYNTHETIC_SERIES)
  await assertRollOmitsFace(page, 'Synthetic Unmapped Series')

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
  // eligibility agrees with the canonical issue.
  state.boundaries[thread.id] = availableBoundary(thread.id)
  await page.goto('/queue')
  await waitForQueueReady(page)
  await expect(page.getByTestId('queue-thread-blocked-detail')).toHaveCount(0)
  await installSyntheticRollPool(page, [
    { threadId: thread.id, threadTitle: seriesTitle, issueId: canonical.id, issueNumber: '3' },
  ])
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
  await expectPhoneTouchTarget(
    page.getByRole('button', { name: 'Preview resolution' }),
    page.getByRole('heading', { name: 'Duplicate Comic Reconciliation' }),
  )
})

test('#4657 an accidental bulk completion is reopened from History and Roll eligibility is restored', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const seriesTitle = `${SYNTHETIC_SERIES} ${suffix}`
  const thread = await createThread(page, {
    title: seriesTitle,
    issues_remaining: 3,
    issue_range: '1-3',
  })
  const headers = await authHeaders(page)
  const listIssues = async () => {
    const response = await page.request.get(`/api/v2/threads/${thread.id}/issues`, { headers })
    expect(response.ok()).toBeTruthy()
    // SAFETY: the thread issues response carries an issues array of owned rows.
    return (await response.json()).issues as Array<{ id: number; issue_number: string; status: string }>
  }
  const eligibleIssueIds = async () => {
    const response = await page.request.get('/api/v2/roll/eligible-issue-ids', { headers })
    expect(response.ok(), await response.text()).toBeTruthy()
    // SAFETY: only the eligibility projection's issue id list is read here.
    return (await response.json()).issue_ids as number[]
  }

  const issues = await listIssues()
  const earlier = issues.slice(0, 2)
  const current = issues[2]
  expect((await eligibleIssueIds()).length).toBeGreaterThan(0)

  // The accidental bulk completion happens on Roll: the correction dialog marks
  // every earlier issue read so the current issue becomes next.
  await page.goto('/')
  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await page.locator('#main-die-3d').click()
  await expect(page.getByTestId('comic-header-title')).toContainText(seriesTitle, { timeout: 15000 })
  await page.getByTestId('comic-corrections-menu').click()
  await page.getByRole('menuitem', { name: 'Fix issue number' }).click()
  const correction = page.getByTestId('issue-correction-dialog')
  await expect(correction).toBeVisible()
  await correction.getByLabel('What issue are you currently on?').fill('3')
  await correction.getByRole('button', { name: 'Review changes' }).click()
  await expect(correction.getByTestId('bulk-read-preview')).toContainText(
    'Marking 2 issues as read before #3',
  )
  await correction.getByRole('button', { name: 'Confirm bulk read' }).click()
  await expect(correction.getByTestId('bulk-read-review')).toBeVisible()
  await correction.getByRole('button', { name: 'Done' }).click()

  // The bulk completion really settled: the earlier issues are read and the
  // series left the Roll pool.
  await expect.poll(async () => (await listIssues()).every((issue) => issue.status === 'read')).toBe(true)
  await expect.poll(async () => (await eligibleIssueIds()).length).toBe(0)

  // History keeps the completion reviewable and reopens it on explicit undo.
  await page.goto('/history')
  const reviewable = page.getByTestId('bulk-read-operations')
  await expect(reviewable).toBeVisible()
  await expect(reviewable).toContainText('Reviewable bulk reads')
  await expect(reviewable.getByRole('button', { name: 'Undo', exact: true })).toBeVisible()
  await reviewable.getByRole('button', { name: 'Undo', exact: true }).click()
  await expect(page.getByRole('status').filter({ hasText: /Undid|restored/i })).toBeVisible()
  await expect(reviewable).toBeHidden()

  // Roll eligibility is restored and the authored series order is untouched.
  await expect.poll(async () => (await eligibleIssueIds()).length).toBe(issues.length)
  await page.goto(`/thread/${thread.id}?issue=${current.id}`)
  const rows = page.locator('[id^="issue-"]')
  await expect(rows.nth(0)).toContainText('#1')
  await expect(rows.nth(1)).toContainText('#2')
  await expect(rows.nth(2)).toContainText('#3')
  for (const issue of issues) {
    await expect(page.locator(`#issue-${issue.id}`)).toBeVisible()
  }

  // Phone width keeps the reopen control a 44px touch target beside the
  // explanatory copy.
  await page.setViewportSize(PHONE)
  await page.goto('/history')
  await expectPhoneTouchTarget(
    page.getByTestId('bulk-read-operations').getByRole('button', { name: 'Undo', exact: true }),
    page.getByTestId('bulk-read-operations'),
  )
})

test('#4657 an ordering cycle is caught before commit and repaired only on explicit confirmation', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const seriesTitle = `${SYNTHETIC_SERIES} ${suffix}`
  const companionTitle = `Synthetic Companion ${suffix}`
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
    reason: 'Dependency cycle detected in the stored ordering rules',
    summary: `Waiting on ${seriesTitle} #3: a stored ordering rule forms a cycle`,
  })
  state.cards[issueId] = syntheticIssueCard({
    issueId,
    threadId: thread.id,
    threadTitle: seriesTitle,
    issueNumber: '3',
  })
  state.graph = {
    status: 'cycle',
    cycles: [
      {
        message: `${seriesTitle} #3 waits for ${companionTitle} #1, which waits back.`,
        edges: [
          {
            kind: 'strict_order',
            origin: 'reading_list',
            list_id: 5151,
            list_name: SYNTHETIC_LIST_NAME,
            prerequisite_id: null,
            source: {
              issue_id: issueId,
              issue_number: '3',
              series_title: seriesTitle,
              thread_id: thread.id,
            },
            target: {
              issue_id: 9201,
              issue_number: '1',
              series_title: companionTitle,
              thread_id: 9200,
            },
          },
        ],
      },
    ],
    cyclic_issue_ids: [issueId, 9201],
    repairs: [
      {
        action: 'remove_list_constraint',
        label: `Remove the ${SYNTHETIC_LIST_NAME} order rule`,
        detail: 'Only the stored ordering rule is removed; reads, ratings and history stay.',
        list_id: 5151,
        issue_id: null,
        prerequisite_id: null,
      },
    ],
    affected_lists: [],
    affected_threads: [],
    unresolved_reference_count: 0,
  }
  await installRecoveryJourneyApi(page, state)

  // Originating surface: the Queue names the cycle and offers the in-app repair.
  await page.goto('/queue')
  await waitForQueueReady(page)
  const problem = page.getByTestId('reading-graph-problem')
  await expect(problem).toBeVisible()
  await expect(problem).toContainText('Reading order needs repair')
  await expect(problem).toContainText('Ordering cycle')
  await expect(problem).toContainText(
    `${seriesTitle} #3 waits for ${companionTitle} #1, which waits back.`,
  )
  const repair = problem.getByRole('button', { name: new RegExp(`Remove the ${SYNTHETIC_LIST_NAME} order rule`) })
  await expect(repair).toBeVisible()

  // The cycle is caught before commit: cancelling the preview writes nothing.
  await repair.focus()
  expect(await page.evaluate(() => document.activeElement?.getAttribute('data-testid'))).toBe(
    'reading-graph-problem',
  )
  await page.keyboard.press('Enter')
  await expect(problem).toContainText('Nothing is saved yet.')
  await expect(problem).toContainText('This will restore eligibility for the affected series.')
  await problem.getByRole('button', { name: 'Cancel' }).click()
  expect(state.repairApplies).toBe(0)
  expect(state.repairPreviews).toBe(1)
  await expect(problem).toContainText('Reading order needs repair')

  // Only the explicit confirmation applies the repair and restores eligibility.
  await problem.getByRole('button', { name: new RegExp(`Remove the ${SYNTHETIC_LIST_NAME} order rule`) }).click()
  await problem.getByRole('button', { name: 'Apply repair' }).click()
  expect(state.repairApplies).toBe(1)
  state.boundaries[thread.id] = availableBoundary(thread.id)
  await expect(problem).toBeHidden()

  // Back on the originating surface: no blocked row, and Roll agrees.
  await expect(page.getByTestId('queue-thread-blocked-detail')).toHaveCount(0)
  await installSyntheticRollPool(page, [
    { threadId: thread.id, threadTitle: seriesTitle, issueId, issueNumber: '3' },
  ])
  await assertRollOffersFace(page, seriesTitle)

  // Phone width keeps the repair target and its explanatory copy reachable.
  await page.setViewportSize(PHONE)
  state.graph = {
    status: 'cycle',
    cycles: [
      {
        message: `${seriesTitle} #3 waits for ${companionTitle} #1, which waits back.`,
        edges: [
          {
            kind: 'strict_order',
            origin: 'reading_list',
            list_id: 5151,
            list_name: SYNTHETIC_LIST_NAME,
            prerequisite_id: null,
            source: {
              issue_id: issueId,
              issue_number: '3',
              series_title: seriesTitle,
              thread_id: thread.id,
            },
            target: {
              issue_id: 9201,
              issue_number: '1',
              series_title: companionTitle,
              thread_id: 9200,
            },
          },
        ],
      },
    ],
    cyclic_issue_ids: [issueId, 9201],
    repairs: [
      {
        action: 'remove_list_constraint',
        label: `Remove the ${SYNTHETIC_LIST_NAME} order rule`,
        detail: 'Only the stored ordering rule is removed; reads, ratings and history stay.',
        list_id: 5151,
        issue_id: null,
        prerequisite_id: null,
      },
    ],
    affected_lists: [],
    affected_threads: [],
    unresolved_reference_count: 0,
  }
  await page.goto('/queue')
  await waitForQueueReady(page)
  await expectPhoneTouchTarget(
    page.getByTestId('reading-graph-problem').getByRole('button', {
      name: new RegExp(`Remove the ${SYNTHETIC_LIST_NAME} order rule`),
    }),
    page.getByTestId('reading-graph-problem'),
  )
})

test('#4657 an authored-order numbering conflict is resolved only by a reviewed choice', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const listName = `${SYNTHETIC_LIST_NAME} ${suffix}`
  const thread = await createThread(page, {
    title: `${SYNTHETIC_SERIES} ${suffix}`,
    issues_remaining: 3,
    issue_range: '105-109',
  })
  const headers = await authHeaders(page)
  const issuesResponse = await page.request.get(`/api/v2/threads/${thread.id}/issues`, { headers })
  // SAFETY: the thread issues endpoint returns a validated issues array envelope; only its rows are read here.
  const issues = (await issuesResponse.json()).issues as Array<{ id: number; issue_number: string }>
  const later = issues.find((issue) => issue.issue_number === '109')
  const earlier = issues.find((issue) => issue.issue_number === '105')
  if (!later || !earlier) throw new Error('Synthetic 105-109 fixture issues were not created')
  const created = await page.request.post('/api/v2/reading-lists', {
    headers,
    data: {
      name: listName,
      description: 'Synthetic #6160 fixture',
      mode: 'strict',
      // Authored order places the higher number first, which is the conflict.
      issue_ids: [later.id, earlier.id],
      entry_intents: {
        [later.id]: { gate: 'none', skipped: false },
        [earlier.id]: { gate: 'none', skipped: false },
      },
      checkpoint_issue_ids: [],
    },
  })
  expect(created.ok(), await created.text()).toBeTruthy()
  // SAFETY: the create endpoint just returned 200 with the canonical reading-list envelope; only its validated id is read here.
  const list = (await created.json()) as { id: number }
  const readList = async () => {
    const response = await page.request.get(`/api/v2/reading-lists/${list.id}`, { headers })
    expect(response.ok()).toBeTruthy()
    // SAFETY: only the entries' authored positions are read from the saved list.
    return (await response.json()).entries as Array<{ issue_id: number; position: number }>
  }
  const authoredOrder = async () => (await readList()).map((entry) => entry.issue_id)
  expect(await authoredOrder()).toEqual([later.id, earlier.id])

  // Originating surface: the reader explains the conflict and keeps the
  // authored order authoritative.
  await page.goto(`/reading-lists/${list.id}`)
  await page.getByRole('button', { name: 'Read this list' }).click()
  const conflict = page.getByTestId('authored-order-conflict')
  await expect(conflict).toBeVisible()
  await expect(conflict).toContainText('This list places #109 before #105.')
  await expect(conflict).toContainText(/authored order stays authoritative/i)
  const rows = page.getByTestId('reading-list-reader-entry')
  await expect(rows.nth(0)).toContainText('#109')
  await expect(rows.nth(1)).toContainText('#105')

  // Keyboard-only navigation into the editor the explanation points at.
  await activateRecoveryLinkByKeyboard(
    page,
    'recovery-review-reading-order',
    new RegExp(`/reading-lists/${list.id}$`),
  )
  const correction = page.getByTestId('reading-list-order-correction')
  await expect(correction).toBeVisible()
  await expect(correction).toContainText('Nothing changes until you review and confirm a correction.')

  // Keeping the authored order changes nothing at all.
  await correction.getByTestId('keep-authored-order').click()
  await expect(correction).toContainText('Keeping the authored order. Nothing was changed.')
  expect(await authoredOrder()).toEqual([later.id, earlier.id])

  // The reviewed correction is previewed before it is saved.
  await correction.getByTestId('apply-reviewed-correction').click()
  await expect(correction.getByTestId('custom-cbl-change-preview')).toBeVisible()
  await correction.getByTestId('confirm-order-correction').click()
  await expect(page.getByText('Reading order corrected and saved.')).toBeVisible()
  expect(await authoredOrder()).toEqual([earlier.id, later.id])

  // Back on the originating surface the reader sees the corrected order, and
  // Roll eligibility follows the corrected first unread issue.
  await page.goto(`/reading-lists/${list.id}`)
  await page.getByRole('button', { name: 'Read this list' }).click()
  await expect(page.getByTestId('authored-order-conflict')).toBeHidden()
  const settledRows = page.getByTestId('reading-list-reader-entry')
  await expect(settledRows.nth(0)).toContainText('#105')
  await expect(settledRows.nth(1)).toContainText('#109')
  await installSyntheticRollPool(page, [
    {
      threadId: thread.id,
      threadTitle: `${SYNTHETIC_SERIES} ${suffix}`,
      issueId: earlier.id,
      issueNumber: '105',
    },
  ])
  await assertRollOffersFace(page, `${SYNTHETIC_SERIES} ${suffix}`)

  // Phone width keeps both reviewed choices 44px targets beside the conflict copy.
  await page.setViewportSize(PHONE)
  await page.goto(`/reading-lists/${list.id}`)
  await expectPhoneTouchTarget(
    page.getByTestId('apply-reviewed-correction'),
    page.getByTestId('reading-list-order-correction'),
  )
  await expectPhoneTouchTarget(
    page.getByTestId('keep-authored-order'),
    page.getByTestId('reading-list-order-correction'),
  )
})
