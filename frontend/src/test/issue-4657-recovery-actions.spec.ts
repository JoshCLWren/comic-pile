/**
 * Issue #4657: a reader must reach the existing recovery control from the
 * Reading List surface where a problem shows up, without raw backend ids in
 * the copy and without silently changing authored order.
 *
 * All titles, issue numbers and ids below are synthetic. The reader/card/
 * boundary payloads are injected through page.route; auth and navigation are
 * real so the deep links are exercised through the actual router.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { authHeaders, createThread, getFirstIssueId } from './helpers'
import type { CustomCBL, ReadingListReader } from '../services/api-custom-cbl'

const SYNTHETIC_SERIES = 'Synthetic Series'
const EARLIER_ISSUE = 9001
const LATER_ISSUE = 9002
const PREREQUISITE_ISSUE = 9003

function syntheticReader(listId: number, name: string): ReadingListReader {
  return {
    list_id: listId,
    name,
    mode: 'strict',
    entries: [
      {
        id: 1,
        position: 1,
        issue_id: EARLIER_ISSUE,
        thread_id: 4101,
        series_name: SYNTHETIC_SERIES,
        issue_number: '109',
        status: 'unread',
        gate: 'none',
        skipped: false,
        is_checkpoint: false,
        availability: 'blocked',
        checkpoint_target_issue_ids: [],
        explanation: {
          is_blocked: true,
          blocking_reasons: ['Strict order in Synthetic List: waiting on Synthetic Series #105'],
          blocking_dependencies: [
            {
              issue_id: PREREQUISITE_ISSUE,
              thread_id: 4102,
              thread_title: 'Synthetic Prerequisite',
              issue_number: '105',
              label: 'Reader prerequisite: waiting on Synthetic Prerequisite #105',
              list_id: null,
            },
          ],
        },
      },
      {
        id: 2,
        position: 2,
        issue_id: LATER_ISSUE,
        thread_id: 4101,
        series_name: SYNTHETIC_SERIES,
        issue_number: '105',
        status: 'unread',
        gate: 'none',
        skipped: false,
        is_checkpoint: false,
        availability: 'blocked',
        checkpoint_target_issue_ids: [],
        explanation: { is_blocked: true, blocking_reasons: [], blocking_dependencies: [] },
      },
    ],
  }
}

test('#4657 Reading List shows named blockers, recovery deep links and an authored-order explanation', async ({ authenticatedPage: page }) => {
  const suffix = `${Date.now()}`
  const listName = `Synthetic List ${suffix}`
  const thread = await createThread(page, {
    title: `Synthetic Seed ${suffix}`,
    issues_remaining: 1,
    total_issues: 1,
  })
  const headers = await authHeaders(page)
  // The list is built from the thread's own first issue: the create endpoint
  // validates issue ids, and a thread id is not an issue id.
  const seedIssueId = await getFirstIssueId(page, thread.id)
  const created = await page.request.post('/api/v2/reading-lists', {
    headers,
    data: {
      name: listName,
      description: 'Synthetic #4657 fixture',
      mode: 'strict',
      issue_ids: [seedIssueId],
      entry_intents: { [seedIssueId]: { gate: 'none', skipped: false } },
      checkpoint_issue_ids: [],
    },
  })
  expect(created.ok(), await created.text()).toBeTruthy()
  // SAFETY: the create endpoint just returned 200 with the canonical reading-list envelope; only its validated id is read here.
  const list = (await created.json()) as CustomCBL
  expect(list.id).toBeGreaterThan(0)

  await page.route('**/api/v2/reading-graph', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ status: 'ok', cycles: [], repairs: [], unresolved_reference_count: 0 }),
    })
  })
  await page.route(`**/api/v2/reading-lists/${list.id}/reader`, async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(syntheticReader(list.id, listName)),
    })
  })
  await page.route('**/api/v2/issues/cards', async (route) => {
    // SAFETY: the cards request in this spec is the JSON envelope posted by the reader with an issue_ids array; only that field is read.
    const ids = (route.request().postDataJSON() as { issue_ids?: number[] }).issue_ids ?? []
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({
        items: ids.map((issueId) => ({
          issue_id: issueId,
          thread_id: 4101,
          thread_title: SYNTHETIC_SERIES,
          issue_number: issueId === EARLIER_ISSUE ? '109' : '105',
          status: 'unread',
          rating: null,
          mapping_state: 'unmapped',
          has_confirmed_identity: false,
        })),
      }),
    })
  })
  await page.route('**/api/v2/tags/effective/threads/*/issues', async (route) => {
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify({ thread_id: 4101, issues: [] }),
    })
  })

  await page.goto(`/reading-lists/${list.id}`)
  await page.getByRole('button', { name: 'Read this list' }).click()

  const banner = page.getByTestId('reading-list-first-actionable')
  await expect(banner).toBeVisible()
  await expect(banner).toContainText('Synthetic Series #109')
  await expect(banner.getByRole('link', { name: 'Synthetic Series #109' })).toHaveAttribute(
    'href', `/thread/4101?issue=${EARLIER_ISSUE}#issue-${EARLIER_ISSUE}`,
  )
  await expect(banner).toContainText('Strict order in Synthetic List')
  await expect(banner.getByTestId('recovery-edit-blocked-prerequisite')).toHaveAttribute(
    'href', '/thread/4102?prerequisites=1',
  )
  await expect(banner.getByTestId('recovery-review-reading-order')).toHaveAttribute(
    'href', `/reading-lists/${list.id}`,
  )
  await expect(banner.getByTestId('recovery-map-exact-issue')).toHaveAttribute(
    'href', `/thread/4101?issue=${EARLIER_ISSUE}#issue-${EARLIER_ISSUE}`,
  )

  const conflict = page.getByTestId('authored-order-conflict')
  await expect(conflict).toContainText('This list places #109 before #105.')
  await expect(conflict).toContainText(/authored order stays authoritative/i)
  await expect(conflict.getByTestId('recovery-review-reading-order')).toHaveAttribute(
    'href', `/reading-lists/${list.id}`,
  )

  // The authored order stays exactly as authored: #109 still precedes #105.
  const rows = page.getByTestId('reading-list-reader-entry')
  await expect(rows).toHaveCount(2)
  await expect(rows.nth(0)).toContainText('#109')
  await expect(rows.nth(1)).toContainText('#105')

  // Keyboard: the named recovery control is reachable and keeps intent.
  await banner.getByTestId('recovery-edit-blocked-prerequisite').focus()
  await page.keyboard.press('Enter')
  await expect(page).toHaveURL(/\/thread\/4102\?prerequisites=1$/)
  await page.goBack()
  await expect(page).toHaveURL(new RegExp(`/reading-lists/${list.id}\\?view=reader$`))
  await expect(page.getByTestId('authored-order-conflict')).toBeVisible()
  await page.reload({ waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('authored-order-conflict')).toBeVisible()
  expect(await page.evaluate(() => document.activeElement?.getAttribute('data-testid'))).not.toBe('reading-list-entry')
  await expect(rows.nth(0)).toContainText('#109')
  await expect(rows.nth(1)).toContainText('#105')

  // Phone width keeps the explanatory copy and deep links reachable.
  await page.setViewportSize({ width: 390, height: 844 })
  await expect(page.getByTestId('authored-order-conflict')).toBeVisible()
  const mobileRecoveryLink = page.getByTestId('reading-list-first-actionable').getByTestId('recovery-map-exact-issue')
  await expect(mobileRecoveryLink).toBeVisible()
  const mobileTarget = await mobileRecoveryLink.boundingBox()
  expect(mobileTarget?.height).toBeGreaterThanOrEqual(44)

  // Review reading order targets this same route without the reader query. The
  // canonical editor must replace the reader even though the route stays mounted.
  await conflict.getByTestId('recovery-review-reading-order').click()
  await expect(page).toHaveURL(new RegExp(`/reading-lists/${list.id}$`))
  await expect(page.getByRole('button', { name: 'Read this list' })).toBeVisible()
  await expect(page.getByTestId('authored-order-conflict')).not.toBeVisible()
  await page.goBack()
  await expect(page).toHaveURL(new RegExp(`/reading-lists/${list.id}\\?view=reader$`))
  await expect(page.getByTestId('authored-order-conflict')).toBeVisible()
})
