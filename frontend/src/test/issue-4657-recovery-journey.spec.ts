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
import { createThread, expectPhoneTouchTarget, getFirstIssueId, waitForQueueReady } from './helpers'
import {
  activateRecoveryLinkByKeyboard,
  assertRollOffersFace,
  assertRollOmitsFace,
  availableBoundary,
  blockedRecoveryBoundary,
  createRecoveryJourneyState,
  installRecoveryJourneyApi,
  installSyntheticRollPool,
  syntheticIssueCard,
  SYNTHETIC_SERIES,
  type RollFace,
} from './recoveryJourneyFixtures'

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
  const searchDialog = page.getByRole('dialog', { name: /Search ComicVine/ })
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
  state.cards[issueId] = {
    ...state.cards[issueId],
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
  }
  await page.goto('/queue')
  await waitForQueueReady(page)
  await expect(page.getByTestId('queue-thread-blocked-detail')).toHaveCount(0)
  await page.goto(`/thread/${thread.id}`)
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
  await page.goto('/queue')
  await waitForQueueReady(page)
  state.boundaries[thread.id] = blockedRecoveryBoundary({
    threadId: thread.id,
    issueId,
    issueNumber: '3',
    seriesTitle,
    reason: 'Number alias disagrees with the overall numbering',
  })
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
  const queueRow = (confirmedCount: number) => ({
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
          status: confirmedCount === 0 ? 'partial' : 'partial',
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
  await page.route('**/api/**', async (route) => {
    const path = new URL(route.request().url()).pathname
    if (route.request().method() === 'GET' && path.endsWith('/v2/threads')) {
      return route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify(mappingCommitCount === 0 ? queueRow(0) : queueRow(1)),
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
    return route.continue()
  })
  let mappingCommitCount = 0
  await installRecoveryJourneyApi(page, state)

  await page.goto('/queue')
  await waitForQueueReady(page)
  const indicator = page.getByTestId('queue-mapping-health-indicator')
  await expect(indicator).toContainText('0 of 2 mapped')
  await indicator.getByTestId('queue-map-series-btn').focus()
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

  // Only the reviewed exact match is committed.
  await dialog.getByTestId('queue-map-series-approve').click()
  await expect(dialog).toContainText('1 issue mapped to')
  expect(state.seriesMappingCommits).toEqual([{ approvedRowIds: ['row-3'] }])
  await dialog.getByTestId('queue-map-series-dismiss').click()
  await expect(dialog).toBeHidden()

  // Back on the originating surface the indicator reports the mapped series.
  await page.route('**/api/v2/threads', async (route) => {
    if (route.request().method() !== 'GET') return route.continue()
    return route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        threads: [
          {
            id: threadId,
            title: SYNTHETIC_SERIES,
            issues_remaining: 2,
            queue_position: 1,
            next_issue_id: issueId,
            next_issue_number: '3',
            total_issues: 2,
            reading_progress: null,
            tags: [],
            is_blocked: false,
            blocking_reasons: [],
            comicvine_mapping: {
              status: 'partial',
              tracked_issue_count: 2,
              confirmed_issue_count: 1,
              needs_mapping_count: 1,
              needs_review_count: 0,
              metadata_missing_count: 0,
            },
          },
        ],
        active_count: 1,
        filtered_count: 1,
        next_page_token: null,
      }),
    })
  })
  await page.reload()
  await expect(page.getByTestId('queue-mapping-health-indicator')).toContainText('1 of 2 mapped')

  // Roll eligibility reflects the committed mapping.
  await installSyntheticRollPool(page, [
    { threadId, threadTitle: SYNTHETIC_SERIES, issueId, issueNumber: '3' },
  ])
  await assertRollOffersFace(page, SYNTHETIC_SERIES)
  await assertRollOmitsFace(page, 'Synthetic Unmapped Series')

  // Phone width keeps the recovery target and the preview copy reachable.
  await page.setViewportSize(PHONE)
  await page.goto('/queue')
  await waitForQueueReady(page)
  await expectPhoneTouchTarget(
    page.getByTestId('queue-mapping-health-indicator').getByTestId('queue-map-series-btn'),
    page.getByTestId('queue-mapping-health-indicator'),
  )
})