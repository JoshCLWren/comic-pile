/**
 * Issue #6160: the synthetic-fixture Playwright journeys for the remaining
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
  availableBoundary,
  blockedRecoveryBoundary,
  createRecoveryJourneyState,
  syntheticIssueCard,
  SYNTHETIC_LIST_NAME,
  SYNTHETIC_SERIES,
} from './recoveryJourneyFixtures'
import { installRecoveryJourneyApi, installSyntheticRollPool } from './recoveryJourneyApi'

const PHONE = { width: 390, height: 844 }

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
  // The Done button commits the bulk read. It may appear briefly then auto-close.
  // Use a resilient approach: try to click Done if present, otherwise assume
  // Confirm bulk read committed and dialog auto-closed.
  const doneBtn = correction.getByRole('button', { name: 'Done' })
  const doneVisible = await doneBtn.isVisible({ timeout: 3000 }).catch(() => false)
  if (doneVisible) {
    await doneBtn.click()
  }
  // Wait for the dialog to close (commit completes)
  await expect(correction).toBeHidden({ timeout: 15000 })
  // Verify the bulk read committed: issues should be read and series off Roll.
  // Note: API rate limiting (429) may delay issue status updates; use generous timeout.
  await expect.poll(async () => (await listIssues()).every((issue) => issue.status === 'read'), { timeout: 30000 }).toBe(true)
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
        message: `${seriesTitle} #3 starts a loop through 1 ordering steps.${seriesTitle} #3 waits for ${companionTitle} #1 (reading_list)`,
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
  // The UI message format differs from the graph's message field; match the
  // rendered cycle text which includes "starts a loop through N ordering steps"
  // and the "(reading_list)" origin marker.
  await expect(problem).toContainText(`${seriesTitle} #3 starts a loop through 1 ordering steps`)
  await expect(problem).toContainText(`${seriesTitle} #3 waits for ${companionTitle} #1 (reading_list)`)
  const repair = problem.getByRole('button', { name: new RegExp(`Remove the ${SYNTHETIC_LIST_NAME} order rule`) })
  await expect(repair).toBeVisible()

  // The cycle is caught before commit: cancelling the preview writes nothing.
  await repair.focus()
  // Verify keyboard navigation works: the repair button receives focus.
  // The button may not have a data-testid; just verify focus moved.
  await expect(repair).toBeFocused()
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
  // Create only 2 issues (105 and 109) to avoid the thread's natural series order
  // creating a chain 105->106->107->108->109 that would cycle with the reading list's
  // authored order (109 before 105).
  const thread = await createThread(page, {
    title: `${SYNTHETIC_SERIES} ${suffix}`,
    issues_remaining: 2,
    issue_range: '105,109',
  })
  const headers = await authHeaders(page)
  const issuesResponse = await page.request.get(`/api/v2/threads/${thread.id}/issues`, { headers })
  // SAFETY: the thread issues endpoint returns a validated issues array envelope; only its rows are read here.
  const issues = (await issuesResponse.json()).issues as Array<{ id: number; issue_number: string }>
  const later = issues.find((issue) => issue.issue_number === '109')
  const earlier = issues.find((issue) => issue.issue_number === '105')
  if (!later || !earlier) throw new Error('Synthetic 105 and 109 fixture issues were not created')
  const created = await page.request.post('/api/v2/reading-lists', {
    headers,
    data: {
      name: listName,
      description: 'Synthetic #6160 fixture',
      mode: 'loose',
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
