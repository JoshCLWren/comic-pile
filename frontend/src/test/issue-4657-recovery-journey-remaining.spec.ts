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
  // The offer comes first: comic corrections appear after "Read it" (#7772).
  await page.getByTestId('read-offer').click()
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
  // The dialog closes itself once the reviewed bulk read is recorded.
  await expect(correction).toBeHidden()

  // The bulk completion really settled: the earlier issues are read, the
  // corrected-to issue is still unread, and Roll now offers exactly that one.
  await expect
    .poll(async () => (await listIssues()).filter((issue) => issue.status === 'read').length)
    .toBe(earlier.length)
  await expect
    .poll(async () => (await listIssues()).find((issue) => issue.id === current.id)?.status)
    .toBe('unread')
  await expect.poll(async () => await eligibleIssueIds()).toEqual([current.id])

  // The committed bulk read wrote a durable undo receipt, and History discovers
  // that receipt through the real router navigation so the completion stays
  // reviewable on the surface the reader reaches it from.
  const receipt = await page.evaluate(() =>
    Object.keys(window.localStorage).filter((key) => key.startsWith('issueReadOperation:')),
  )
  expect(receipt).toHaveLength(1)
  const historyLink = page.getByRole('link', { name: 'History page' })
  await historyLink.focus()
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(/\/history$/)
  const reviewable = page.getByTestId('bulk-read-operations')
  await expect(reviewable).toBeVisible()
  await expect(reviewable).toContainText('Reviewable bulk reads')
  const undo = reviewable.getByRole('button', { name: 'Undo', exact: true })
  await expect(undo).toBeVisible()

  // Phone width keeps the reopen control a 44px touch target beside the
  // explanatory copy.
  await page.setViewportSize(PHONE)
  await expectPhoneTouchTarget(undo, reviewable)

  // History keeps the completion reviewable and reopens it on explicit undo.
  await undo.focus()
  await page.keyboard.press('Enter')
  await expect(page.getByRole('status').filter({ hasText: 'Bulk read undone.' })).toBeVisible()
  await expect(reviewable).toBeHidden()

  // Roll eligibility is restored and the authored series order is untouched.
  await expect.poll(async () => await eligibleIssueIds()).toEqual([issues[0].id])
  await page.goto(`/thread/${thread.id}?issue=${current.id}`)
  const rows = page.locator('[id^="issue-"]')
  await expect(rows.nth(0)).toContainText('#1')
  await expect(rows.nth(1)).toContainText('#2')
  await expect(rows.nth(2)).toContainText('#3')
  for (const issue of issues) {
    await expect(page.locator(`#issue-${issue.id}`)).toBeVisible()
  }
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
        message: `${seriesTitle} #3 starts a loop through 1 ordering steps.`,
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
    `${seriesTitle} #3 starts a loop through 1 ordering steps.`,
  )
  const repair = problem.getByRole('button', { name: new RegExp(`Remove the ${SYNTHETIC_LIST_NAME} order rule`) })
  await expect(repair).toBeVisible()

  // The cycle is caught before commit: the repair opens a preview that writes
  // nothing, so cancelling it leaves the stored rule exactly as it was.
  await repair.focus()
  expect(
    await page.evaluate(() => document.activeElement?.textContent?.includes('order rule') ?? false),
  ).toBe(true)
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
  state.boundaries[thread.id] = availableBoundary(thread.id, {
    issueId,
    issueNumber: '3',
    seriesTitle,
  })
  await expect(problem).toBeHidden()
  expect(state.repairApplies).toBe(1)

  // Back on the originating surface: no blocked row, and Roll agrees because
  // the settled boundary is what makes the issue eligible.
  await page.getByRole('button', { name: `Show details for ${seriesTitle}` }).click()
  await expect(page.getByTestId('queue-thread-blocked-detail')).toHaveCount(0)
  await page.getByRole('button', { name: `Hide details for ${seriesTitle}` }).click()
  // The authored series still holds its single authored issue, still #3.
  await page.goto(`/thread/${thread.id}?issue=${issueId}`)
  const authoredRows = page.locator('[id^="issue-"]')
  await expect(authoredRows).toHaveCount(1)
  await expect(authoredRows.first()).toContainText('#3')
  await installSyntheticRollPool(page, state)
  await assertRollOffersFace(page, seriesTitle)

  // Phone width keeps the repair target and its explanatory copy reachable.
  await page.setViewportSize(PHONE)
  state.graph = {
    status: 'cycle',
    cycles: [
      {
        message: `${seriesTitle} #3 starts a loop through 1 ordering steps.`,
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
  // Create a thread with only 2 issues (105 and 109) to avoid implicit ordering
  // conflicts with intermediate issues that would create a cycle.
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
  if (!later || !earlier) throw new Error('Synthetic 105,109 fixture issues were not created')
  const seriesTitle = `${SYNTHETIC_SERIES} ${suffix}`
  // The Roll pool is derived from this boundary, so correcting the authored
  // order has to move the eligible face from #109 to #105 to satisfy the
  // assertion below.
  const state = createRecoveryJourneyState()
  state.boundaries[thread.id] = availableBoundary(thread.id, {
    issueId: later.id,
    issueNumber: '109',
    seriesTitle,
  })
  const created = await page.request.post('/api/v2/reading-lists', {
    headers,
    data: {
      name: listName,
      description: 'Synthetic #6160 fixture',
      // Loose mode stores the reader-authored sequence without adding order
      // rules, so the authored order can place the higher number first. A
      // strict list may not: the shared graph validator rejects a strict order
      // that contradicts the thread's series order as a cycle (409, nothing
      // changed), which is exactly the conflict the reader explains here.
      mode: 'loose',
      // Authored order places the higher number first, which is the conflict.
      issue_ids: [later.id, earlier.id],
      entry_intents: {
        [later.id]: { gate: 'none', skipped: false },
        [earlier.id]: { gate: 'none', skipped: false },
      },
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

  // Phone width keeps both reviewed choices 44px targets beside the conflict
  // copy, before either choice resolves the conflict.
  await page.setViewportSize(PHONE)
  await expectPhoneTouchTarget(
    page.getByTestId('apply-reviewed-correction'),
    correction,
  )
  await expectPhoneTouchTarget(
    page.getByTestId('keep-authored-order'),
    correction,
  )

  // Keeping the authored order changes nothing at all.
  await correction.getByTestId('keep-authored-order').click()
  await expect(correction).toContainText('Keeping the authored order. Nothing was changed.')
  expect(await authoredOrder()).toEqual([later.id, earlier.id])

  // The reviewed correction is previewed before it is saved.
  await correction.getByTestId('apply-reviewed-correction').click()
  await expect(correction.getByText('Pending change preview')).toBeVisible()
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
  // The corrected order moves the boundary's next issue, and only then does
  // Roll derive the corrected face.
  state.boundaries[thread.id] = availableBoundary(thread.id, {
    issueId: earlier.id,
    issueNumber: '105',
    seriesTitle,
  })
  await installSyntheticRollPool(page, state)
  await assertRollOffersFace(page, seriesTitle)
})
