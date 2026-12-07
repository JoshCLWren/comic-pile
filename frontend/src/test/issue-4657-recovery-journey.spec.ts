/**
 * Issue #4657 closure journey on synthetic representative fixtures (child #6160).
 *
 * Six recovery flows run through the real router and the shared authenticated
 * page fixtures. Each returns to its originating surface, proves the authored
 * Reading List order never moved and that the real Roll pool still offers the
 * series. Every recovery entry point is reachable by keyboard, and at 390px each
 * actionable target keeps the 44px minimum with its explanatory copy visible.
 * No real title, issue id or account identifier appears here.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread, waitForQueueReady } from './helpers'
import {
  RECOVERY_LIST_NAME,
  RECOVERY_SERIES,
  bulkReadOperation,
  confirmedIdentity,
  createRecoveryList,
  cycleGraph,
  duplicateDetect,
  duplicatePreview,
  expectAuthoredOrderUnchanged,
  expectMinTouchTarget,
  expectRollEligible,
  healthyGraph,
  openRecoveryReader,
  openRecoveryReaderThen,
  recoveryThreadIssueIds,
  syntheticRecoveryCard,
  syntheticRecoveryList,
  unconfirmedIdentity,
  type RecoveryReaderFixture,
} from './recoveryJourneyFixtures'

const ALIAS_REASONS = [
  'Story number alias differs from overall numbering',
  'Not mapped to an exact provider issue',
]
const DUPLICATE_REASONS = ['Potential duplicate issue detected for this comic']
const BULK_REASONS = ['Accidental bulk completion changed this issue']

function createSyntheticThread(page: Page) {
  return createThread(page, { title: RECOVERY_SERIES, issues_remaining: 2, total_issues: 2 })
}

test('#4657 journey: an arc-local number is corrected with an alias and an exact match', async ({
  authenticatedPage: page,
}) => {
  const thread = await createSyntheticThread(page)
  const fx = await openRecoveryReaderThen(page, thread.id, ALIAS_REASONS)
  const exactHref = `/thread/${thread.id}?issue=${fx.issueIds[0]}#issue-${fx.issueIds[0]}`
  const banner = page.getByTestId('reading-list-first-actionable')
  const aliasLink = banner.getByTestId('recovery-fix-number-alias')
  await expect(aliasLink).toHaveAttribute('href', exactHref)
  await banner.getByTestId('recovery-map-exact-issue').focus();
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await expect(page).toHaveURL(exactHref);

  await aliasLink.focus()
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(new RegExp(`/thread/${thread.id}\\?issue=${fx.issueIds[0]}`))

  const trigger = page.getByTestId(`issue-card-trigger-${fx.issueIds[0]}`)
  await expect(trigger).toBeVisible()
  await trigger.locator('button').first().click()
  const card = trigger.getByTestId('comic-issue-card')
  await card.getByTestId('comic-issue-edit-alias').click()
  const editor = card.getByTestId('comic-issue-alias-editor')
  await editor.getByRole('textbox').fill('109')
  await page.route(`**/api/v2/issues/${fx.issueIds[0]}`, (route) => {
    if (route.request().method() !== 'PATCH') return route.continue()
    return route.fulfill({
      json: {
        issue: syntheticRecoveryCard(fx, fx.issueIds[0]),
        thread: { thread_id: thread.id, status: 'active', issues_remaining: 2 },
        read_event_created: false, rating_event_created: false, replayed: false,
      },
    })
  })
  fx.alias = '109'
  const aliasWrite = page.waitForResponse(
    (response) => response.request().method() === 'PATCH'
      && response.url().endsWith(`/api/v2/issues/${fx.issueIds[0]}`),
  )
  await editor.getByRole('button', { name: 'Save alias' }).click()
  await aliasWrite
  await expect(trigger.getByTestId('comic-issue-alias-number')).toContainText('109')

  await page.route('**/api/v2/comicvine/search/series**', (route) => route.fulfill({
    json: {
      query: RECOVERY_SERIES, total_available: 1, offset: 0, limit: 20,
      has_more: false, next_offset: null,
      results: [{
        comicvine_volume_id: 99001, name: 'Synthetic Volume', publisher: 'Synthetic Publisher',
        start_year: 2020, issue_count: 12, site_detail_url: null, image_url: null,
      }],
    },
  }))
  await page.route('**/api/v2/comicvine/series/99001/issues**', (route) => route.fulfill({
    json: {
      comicvine_volume_id: 99001, series_name: 'Synthetic Volume',
      issues: [
        { comicvine_issue_id: 880109, issue_number: '109', name: 'Synthetic Overall 109', image_url: null },
        { comicvine_issue_id: 880105, issue_number: '105', name: 'Synthetic Overall 105', image_url: null },
      ],
    },
  }))
  await page.route(`**/api/v2/comicvine/issues/${fx.issueIds[0]}/identity`, (route) => route.fulfill({
    json: fx.mappingState === 'confirmed' ? confirmedIdentity(fx.issueIds[0], thread.id) : unconfirmedIdentity(fx.issueIds[0], thread.id),
  }))
  await page.route(`**/api/v2/comicvine/issues/${fx.issueIds[0]}/identity:confirm`, (route) => {
    fx.mappingState = 'confirmed'
    return route.fulfill({ json: confirmedIdentity(fx.issueIds[0], thread.id) })
  })

  await card.getByTestId('comic-mapping-map').click()
  const search = page.getByRole('dialog', { name: 'Find ComicVine Match' })
  await expect(search).toBeVisible()
  await search.getByRole('button').filter({ hasText: 'Synthetic Volume' }).click()
  const issues = page.getByRole('dialog', { name: 'Select Issue' })
  const exactIssue = issues.getByRole('button').filter({ hasText: 'Synthetic Overall 109' })
  await expect(exactIssue).toBeVisible()
  await exactIssue.click()
  await expect(page.getByRole('dialog', { name: 'Confirm Match' })).toContainText('Synthetic Overall 109')
  await page.getByRole('button', { name: 'Confirm Identity' }).click()
  await expect(trigger.getByTestId('comic-mapping-status')).toHaveAttribute('data-mapping-status', 'linked')

  await expectAuthoredOrderUnchanged(page, fx)
  await expectRollEligible(page, RECOVERY_SERIES)

  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(`/reading-lists/${fx.listId}?view=reader`, { waitUntil: 'domcontentloaded' })
  const mobileAlias = page.getByTestId('reading-list-first-actionable').getByTestId('recovery-fix-number-alias')
  await expect(mobileAlias).toBeVisible()
  await expectMinTouchTarget(mobileAlias)
  await expect(page.getByTestId('reading-list-first-actionable')).toContainText(ALIAS_REASONS[0])
})

test('#4657 journey: a safe sibling mapping preview is approved from Queue', async ({ page, fixtures }) => {
    // Assert authored order remains unchanged
    await expectAuthoredOrderUnchanged(page, fixtures);

  authenticatedWithThreadsPage: page,
}) => {
  let originIssueId = 0
  let committedRows: string[] | null = null
  await page.route('**/api/v2/comicvine/search/series**', (route) => route.fulfill({
    json: {
      query: 'Test Thread', total_available: 1, offset: 0, limit: 20,
      has_more: false, next_offset: null,
      results: [{
        comicvine_volume_id: 6566, name: 'Synthetic Sibling Volume',
        publisher: 'Synthetic Publisher', start_year: 2019, issue_count: 8,
        site_detail_url: null, image_url: null,
      }],
    },
  }))
  await page.route('**/api/v2/seriesMappings:preview', async (route) => {
    // SAFETY: the queue preview posts origin_issue_id; only that field is read.
    originIssueId = (route.request().postDataJSON() as { origin_issue_id: number }).origin_issue_id
    await route.fulfill({
      json: {
        preview_token: 'synthetic-sibling-preview',
        issued_at: 1,
        expires_at: null,
        scope: {
          status: 'available',
          scope_key: 'synthetic-scope',
          origin_issue_id: originIssueId,
          series_label: 'Test Thread 1',
          basis: 'queue_thread_bootstrap_exact_match',
        },
        provider_series: null,
        counts: { already_confirmed: 0, safe_exact_match: 1, needs_review_ambiguous: 0, needs_review_conflict: 0, unresolved: 0, excluded_special: 0 },
        rows: [{
          row_id: `issue:${originIssueId}`, issue_id: originIssueId, issue_number: '1',
          title: 'Test Thread 1 #1', classification: 'safe_exact_match', thread_id: 1,
          thread_title: 'Test Thread 1', current_mapping_status: null, proposed_mapping: true,
          default_selected: true, reason: null,
        }],
      },
    })
  })
  await page.route('**/api/v2/series-mapping-commits', async (route) => {
    // SAFETY: this test owns the approval and reads only the approved row ids.
    committedRows = (route.request().postDataJSON() as { approved_row_ids: string[] }).approved_row_ids
    await route.fulfill({
      json: {
        idempotency_key: 'synthetic-sibling-idempotency',
        confirmed_issue_ids: [originIssueId],
        already_confirmed_issue_ids: [],
        needs_review_issue_ids: [],
        hydration_queued_issue_ids: [],
        series_mapping: { provider: 'comicvine', external_id: '6566', status: 'confirmed', evidence_source: 'user_confirmed' },
      },
    })
  })

  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await waitForQueueReady(page)
  const mapSeries = page.getByRole('button', { name: 'Map series', exact: true }).first()
  await mapSeries.focus()
  await page.keyboard.press('Enter')
  const dialog = page.getByTestId('queue-map-series-dialog')
  await expect(dialog).toBeVisible()
  await dialog.getByTestId('queue-map-series-result').click()
  await expect(dialog.getByTestId('queue-map-series-preview')).toBeVisible()
  await expect(dialog.getByText('Exact match', { exact: true })).toBeVisible()
  const approve = dialog.getByTestId('queue-map-series-approve')
  await expect(approve).toContainText('Map 1 issue')
  await approve.focus()
  await page.keyboard.press('Enter')
  await expect.poll(() => committedRows).toEqual([`issue:${originIssueId}`])
  await expect(page.getByTestId('queue-map-series-dialog')).toHaveCount(0)

  await expect(page).toHaveURL(/\/queue$/)
  await expect(page.getByTestId('queue-thread-item').first()).toContainText('Test Thread 1')
  await expectRollEligible(page, 'Test Thread 1')

  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await page.getByRole('button', { name: 'Map series', exact: true }).first().click()
  const mobileDialog = page.getByTestId('queue-map-series-dialog')
  await mobileDialog.getByTestId('queue-map-series-result').click()
  const mobileApprove = mobileDialog.getByTestId('queue-map-series-approve')
  await expect(mobileApprove).toContainText('Map 1 issue')
  await expectMinTouchTarget(mobileApprove)
  await expect(mobileDialog.getByTestId('queue-map-series-preview')).toBeVisible()
})

test('#4657 journey: duplicate resolution is previewed, applied and undone', async ({
  authenticatedPage: page,
}) => {
  const thread = await createSyntheticThread(page)
  const fx = await openRecoveryReaderThen(page, thread.id, DUPLICATE_REASONS)
  await page.route('**/api/v2/issue-duplicate-reconciliation/detect', (route) => route.fulfill({
    json: duplicateDetect(fx.issueIds[0], fx.issueIds[1]),
  }))
  await page.route('**/api/v2/issue-duplicate-reconciliation/preview', (route) => route.fulfill({
    json: duplicatePreview(fx.issueIds[0], fx.issueIds[1]),
  }))
  await page.route('**/api/v2/issue-duplicate-reconciliation/apply', (route) => route.fulfill({
    json: {
      canonical_issue_id: fx.issueIds[0], merged_issue_ids: [fx.issueIds[1]],
      moved_event_ids: [], moved_list_entry_ids: [], moved_mapping_ids: [],
      suppressed_duplicate_issue_ids: [fx.issueIds[1]], undo_snapshot_id: 55, warnings: [],
    },
  }))
  await page.route('**/api/v2/issue-duplicate-reconciliation/undo', (route) => route.fulfill({
    json: { reconciliation_id: 55, undone: true, warnings: [] },
  }))

  const link = page.getByTestId('reading-list-first-actionable').getByTestId('recovery-resolve-duplicate')
  await expect(link).toHaveAttribute('href', '/duplicate-reconciliation')
  await link.focus()
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(/\/duplicate-reconciliation$/)

  await page.getByRole('button', { name: /Synthetic duplicate advisory/ }).click()
  await page.getByRole('button', { name: 'Preview resolution' }).click()
  await expect(page.getByText('Synthetic safe link')).toBeVisible()
  await page.getByRole('button', { name: 'Apply reconciliation' }).click()
  await expect(page.getByText('Reconciled. Undo ID: 55')).toBeVisible()
  const undo = page.getByRole('button', { name: 'Undo #55' })
  await undo.focus()
  await page.keyboard.press('Enter')
  await expect(page.getByText('Undid reconciliation 55')).toBeVisible()

  await expectAuthoredOrderUnchanged(page, fx)
  await expectRollEligible(page, RECOVERY_SERIES)

  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(`/reading-lists/${fx.listId}?view=reader`, { waitUntil: 'domcontentloaded' })
  const mobileLink = page.getByTestId('reading-list-first-actionable').getByTestId('recovery-resolve-duplicate')
  await expect(mobileLink).toBeVisible()
  await expectMinTouchTarget(mobileLink)
  await expect(page.getByTestId('reading-list-first-actionable')).toContainText(DUPLICATE_REASONS[0])
})

test('#4657 journey: an accidental bulk completion is reopened from History', async ({
  authenticatedPage: page,
}) => {
  const thread = await createSyntheticThread(page)
  const fx = await openRecoveryReaderThen(page, thread.id, BULK_REASONS)
  await page.route('**/api/v2/issue-read-operations/77', (route) => route.fulfill({
    json: bulkReadOperation(77, fx.issueIds[0], thread.id),
  }))
  await page.route('**/api/v2/issue-read-operations/77/undo', (route) => route.fulfill({
    json: { skipped_issue_ids: [] },
  }))
  await page.evaluate((key) => localStorage.setItem(key, '1'), `issueReadOperation:${thread.id}:77`)

  const link = page.getByTestId('reading-list-first-actionable').getByTestId('recovery-undo-bulk-action')
  await expect(link).toHaveAttribute('href', '/history')
  await link.focus()
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(/\/history$/)
  const section = page.getByTestId('bulk-read-operations')
  await expect(section).toBeVisible()
  await expect(section).toContainText('Operation #77')
  const undo = section.getByRole('button', { name: 'Undo', exact: true })
  await undo.focus()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('status').filter({ hasText: 'Bulk read undone.' })).toBeVisible()
  const receiptsRemain = await page.evaluate(() =>
    Object.keys(localStorage).some((key) => key.startsWith('issueReadOperation:')),
  )
  expect(receiptsRemain).toBe(false)

  await expectAuthoredOrderUnchanged(page, fx)
  await expectRollEligible(page, RECOVERY_SERIES)

  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(`/reading-lists/${fx.listId}?view=reader`, { waitUntil: 'domcontentloaded' })
  const mobileLink = page.getByTestId('reading-list-first-actionable').getByTestId('recovery-undo-bulk-action')
  await expect(mobileLink).toBeVisible()
  await expectMinTouchTarget(mobileLink)
  await expect(page.getByTestId('reading-list-first-actionable')).toContainText(BULK_REASONS[0])
})

test('#4657 journey: a reading-order cycle is previewed before it is committed', async ({
  authenticatedPage: page,
}) => {
  const thread = await createSyntheticThread(page)
  const issueIds = await recoveryThreadIssueIds(page, thread.id)
  const pair: [number, number] = [issueIds[0], issueIds[1]]
  const listId = await createRecoveryList(page, RECOVERY_LIST_NAME, issueIds)
  const fx: RecoveryReaderFixture = {
    listId,
    threadId: thread.id,
    issueIds: pair,
    reasons: [],
    graph: cycleGraph(pair, thread.id),
  }
  const calls: boolean[] = []
  await page.route('**/api/v2/reading-graph/repairs', (route) => {
    const confirm = (route.request().postDataJSON() // SAFETY: Mocked route only includes 'confirm' property
// SAFETY: Mocked route only includes 'confirm' property
as { confirm?: boolean } // SAFETY: The route is mocked to only return 'confirm' in this test context).confirm === true
    calls.push(confirm)
    return route.fulfill({
      json: {
        applied: confirm, status_before: 'cycle', status_after: confirm ? 'ok' : 'cycle',
        removed: 'Removed the synthetic ordering rule', graph: healthyGraph(),
      },
    })
  })
  await openRecoveryReader(page, fx)

  const problem = page.getByTestId('reading-graph-problem')
  await expect(problem).toBeVisible()
  const repair = problem.getByRole('button', { name: 'Remove synthetic ordering rule' })
  await repair.focus()
  await page.keyboard.press('Enter')
  const apply = problem.getByRole('button', { name: 'Apply repair' })
  await expect(apply).toBeVisible()
  await expect(problem).toContainText('Removed the synthetic ordering rule')
  expect(calls).toEqual([false])
  await apply.focus()
  await page.keyboard.press('Enter')
  await expect.poll(() => calls.filter(Boolean)).toEqual([true])

  await expectAuthoredOrderUnchanged(page, fx)
  await expectRollEligible(page, RECOVERY_SERIES)

  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(`/reading-lists/${fx.listId}?view=reader`, { waitUntil: 'domcontentloaded' })
  const mobileRepair = page.getByTestId('reading-graph-problem').getByRole('button', {
    name: 'Remove synthetic ordering rule',
  })
  await expect(mobileRepair).toBeVisible()
  await expectMinTouchTarget(mobileRepair)
  await expect(page.getByTestId('reading-graph-problem')).toContainText('Reading order needs repair')
})

test('#4657 journey: an authored-order conflict is resolved only by a reviewed choice', async ({
  authenticatedPage: page,
}) => {
  const thread = await createSyntheticThread(page)
  const fx = await openRecoveryReaderThen(page, thread.id, [], { providerNumbers: ['109', '105'] })
  const conflict = page.getByTestId('authored-order-conflict')
  await expect(conflict).toContainText('This list places #109 before #105.')
  await expect(conflict).toContainText(/authored order stays authoritative/i)
  const review = conflict.getByTestId('recovery-review-reading-order')
  await expect(review).toHaveAttribute('href', `/reading-lists/${fx.listId}`)
  await review.focus()
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(new RegExp(`/reading-lists/${fx.listId}$`))

  const writes: Array<{ issue_ids?: number[] }> = []
  let cycleArmed = true
  await page.route(`**/api/v2/reading-lists/${fx.listId}`, (route) => {
    if (route.request().method() !== 'PUT') return route.continue()
    writes.push(route.request().postDataJSON() // SAFETY: Mocked route only includes 'issue_ids' property
as { issue_ids?: number[] })
    if (cycleArmed) {
      return route.fulfill({
        status: 422,
        contentType: 'application/json',
        body: JSON.stringify({
          detail: {
            code: 'reading_list_cycle',
            message: 'Synthetic cycle detected',
            path: [{
              source_issue_id: fx.issueIds[0],
              source_issue_name: `${RECOVERY_SERIES} #1`,
              source_thread_id: thread.id,
              target_issue_id: fx.issueIds[1],
              target_issue_name: `${RECOVERY_SERIES} #2`,
              target_thread_id: thread.id,
              origin: 'list',
              prerequisite_origin: null,
              provenance: [],
            }],
          },
        }),
      })
    }
    return route.fulfill({ json: syntheticRecoveryList(fx) })
  })

  const correction = page.getByTestId('reading-list-order-correction')
  await expect(correction).toBeVisible()
  await expect(correction).toContainText('This list places #109 before #105.')
  const keep = correction.getByTestId('keep-authored-order')
  await keep.focus()
  await page.keyboard.press('Enter')
  await expect(correction.getByText('Keeping the authored order. Nothing was changed.')).toBeVisible()
  expect(writes).toHaveLength(0)

  const applyCorrection = correction.getByTestId('apply-reviewed-correction')
  await applyCorrection.focus()
  await page.keyboard.press('Enter')
  await expect(correction.getByText('Pending change preview')).toBeVisible()
  const confirm = correction.getByTestId('confirm-order-correction')
  await confirm.focus()
  await page.keyboard.press('Enter')
  await expect(correction.getByTestId('order-correction-cycle-error')).toBeVisible()
  expect(writes).toHaveLength(1)

  cycleArmed = false
  await confirm.focus()
  await page.keyboard.press('Enter')
  await expect.poll(() => writes.some((body) => body.issue_ids?.[0] === fx.issueIds[1])).toBe(true)

  await expectAuthoredOrderUnchanged(page, fx)
  await expectRollEligible(page, RECOVERY_SERIES)

  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto(`/reading-lists/${fx.listId}`, { waitUntil: 'domcontentloaded' })
  const mobileCorrection = page.getByTestId('reading-list-order-correction')
  await expect(mobileCorrection).toBeVisible()
  await expectMinTouchTarget(mobileCorrection.getByTestId('apply-reviewed-correction'))
  await expect(mobileCorrection).toContainText('This list places #109 before #105.')
})
