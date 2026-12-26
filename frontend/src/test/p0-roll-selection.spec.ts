/**
 * ROLL-001: User can roll a comic and see the result.
 *
 * Verifies that the dice roll mechanism works end-to-end: the die is visible,
 * clicking it triggers a roll, rolled threads appear in the pool, and clicking
 * a thread enters the rating view.
 *
 * Inventory IDs: ROLL-001
 *
 * #4276 addendum (zero-mock request ledger over these real flows): a Roll
 * move-front/shuffle click settles the retained bootstrap with exactly one
 * authoritative refresh — the move/shuffle mutation's queue-movement
 * invalidation — instead of an invalidation refetch followed by an explicit
 * duplicate `refetchBootstrap()`. Delta counts around the user action make
 * that duplicate fail, and the settled pool state (new order / closed dialog)
 * is the visible acceptance.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import {
  createThread,
  gotoRollPage,
  rollPoolThreadByTitle,
  startRequestLedger,
  waitForRollPageReady,
} from './helpers'
import { openRollCandidates } from './rollCandidates'
import { chooseRollMoreAction } from './rollMoreActions'

test.describe('ROLL-001: Roll selection', () => {
  test('die is visible and clickable on the home page', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Roll Die Thread',
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    const die = page.locator('#main-die-3d')
    await expect(die).toBeVisible()
  })

  test('clicking the die triggers a roll and shows rolled threads', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Rolled Thread',
      issues_remaining: 5,
      total_issues: 5,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()

    // The die is the only Roll action: an authoritative roll opens its rating
    // view directly instead of requiring a second click in a retired board.
    await expect(page.getByTestId('comic-header-title')).toContainText('Rolled Thread', {
      timeout: 15000,
    })
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
  })

  test('clicking an eligible candidate opens its issue actions', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Rating Target Thread',
      issues_remaining: 4,
      total_issues: 4,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    // Selecting an eligible face through the candidate picker opens the shared
    // issue-action surface without issuing a roll (#6045, #6032). The die roll
    // remains the only path into the rating view.
    await openRollCandidates(page)
    await rollPoolThreadByTitle(page, 'Rating Target Thread').click()
    const sheet = page.getByTestId('roll-candidate-actions-modal')
    await expect(sheet).toBeVisible({ timeout: 15000 })
    await expect(sheet).toContainText('Rating Target Thread')
  })

  test('die selector allows choosing different die sizes', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Die Selector Thread',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    const dieSelector = page.locator('#die-selector')
    await expect(dieSelector).toBeVisible()

    const dieTrigger = page.getByTestId('roll-die-size-trigger')
    if (await dieTrigger.isVisible()) {
      await dieTrigger.click()
      await page.getByRole('menuitemradio', { name: 'd20', exact: true }).click()
      await expect(dieTrigger).toHaveAttribute('aria-label', 'Current die d20')
      await expect(dieTrigger).toContainText('d20')
    }
  })

  test('empty queue shows appropriate state instead of crashing', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    const emptyState = page.getByText(/no comics|empty|nothing/i)
    const die = page.locator('#main-die-3d')
    const pool = page.locator('[data-roll-pool]')

    const hasEmpty = await emptyState.isVisible().catch(() => false)
    const hasDie = await die.isVisible().catch(() => false)
    const hasPool = await pool.isVisible().catch(() => false)

    expect(hasEmpty || hasDie || hasPool).toBe(true)
  })

  test('move to front settles the roll pool with one bootstrap refresh (#4276)', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const ledger = startRequestLedger(page)
    await createThread(page, {
      title: 'Move To Front Alpha',
      issues_remaining: 3,
      total_issues: 3,
    })
    const beta = await createThread(page, {
      title: 'Move To Front Beta',
      issues_remaining: 3,
      total_issues: 3,
    })

    await gotoRollPage(page)
    // The permanent board is retired (#6045); eligible faces are reached
    // through the compact candidate picker, which never issues a roll itself.
    await page.getByTestId('roll-candidates-trigger').click()
    const poolRows = page.getByTestId('roll-candidates-dialog').locator('[data-roll-face]')
    await expect(poolRows).toHaveCount(2)

    // Baselines before the user action, so the cold-load and any die warm-up
    // traffic stay outside the measured window completely.
    const before = {
      eligible: ledger.count('GET', '/api/v2/roll/eligible-issue-ids'),
      movePatch: ledger.count('PATCH', `/api/v2/queue-entries/${beta.id}`),
      sessionPost: ledger.count('POST', '/api/v2/readingSessions'),
    }

    // Real move action: the second pool row moves to the front through the
    // action sheet; the settled pool order is the visible acceptance.
    await poolRows.nth(1).click()
    // The picker stays mounted beneath the sheet so Back closes one layer at a
    // time (#7713), so an unscoped `getByRole('dialog')` matches both. Target
    // the sheet by its own test id.
    const sheet = page.getByTestId('roll-candidate-actions-modal')
    await expect(sheet).toBeVisible()
    await sheet.getByRole('button', { name: /Move to Front/ }).click()
    // A completed action closes the whole inspection: the sheet and the picker
    // underneath both go away. Reopen the picker to observe the settled order.
    await expect(sheet).toBeHidden({ timeout: 15000 })
    await expect(page.getByTestId('roll-candidates-dialog')).toBeHidden({ timeout: 15000 })
    await page.getByTestId('roll-candidates-trigger').click()
    await expect(poolRows.first()).toContainText('Move To Front Beta', { timeout: 15000 })
    await page.keyboard.press('Escape')
    await expect(page.getByText(/the comics in this roll did not refresh/i)).not.toBeVisible()
    await expect(
      page.getByText(/failed to move series to front/i),
    ).not.toBeVisible()

    // Exactly one pool refresh per move — owned by the move mutation's
    // queue-movement invalidation. The session was already resolved by the
    // cold Roll load, so the refresh is the read-only GET alone (#4276): the
    // retired explicit pool refetch used to append one more POST
    // /v2/readingSessions and one more eligible-pool GET per move.
    expect(ledger.count('GET', '/api/v2/roll/eligible-issue-ids') - before.eligible).toBe(1)
    expect(ledger.count('POST', '/api/v2/readingSessions') - before.sessionPost).toBe(0)
    expect(ledger.count('PATCH', `/api/v2/queue-entries/${beta.id}`) - before.movePatch).toBe(1)
  })

  test('shuffle confirmation settles once and refreshes the pool once (#4276)', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const ledger = startRequestLedger(page)
    await createThread(page, {
      title: 'Shuffle Pool Alpha',
      issues_remaining: 3,
      total_issues: 3,
    })
    await createThread(page, {
      title: 'Shuffle Pool Beta',
      issues_remaining: 3,
      total_issues: 3,
    })

    await gotoRollPage(page)
    // The permanent board is retired (#6045); eligible faces are reached
    // through the compact candidate picker, which never issues a roll itself.
    await page.getByTestId('roll-candidates-trigger').click()
    const poolRows = page.getByTestId('roll-candidates-dialog').locator('[data-roll-face]')
    await expect(poolRows).toHaveCount(2)
    await page.keyboard.press('Escape')

    const before = {
      eligible: ledger.count('GET', '/api/v2/roll/eligible-issue-ids'),
      orders: ledger.count('POST', '/api/v2/queue-orders'),
      sessionPost: ledger.count('POST', '/api/v2/readingSessions'),
    }

    // The whole-queue shuffle trigger is a More Roll actions menu item
    // (#6939), so it can never be confused with the dialog's confirm button.
    await chooseRollMoreAction(page, 'Shuffle My Comics')
    const confirmDialog = page.getByTestId('shuffle-queue-dialog')
    await expect(confirmDialog).toBeVisible()

    // Real confirmation; the settled acceptance is the closed dialog over a
    // repopulated pool (the reorder itself is deliberately order-agnostic).
    await confirmDialog.getByTestId('confirm-shuffle-queue').click()
    await expect(confirmDialog).toBeHidden({ timeout: 15000 })
    await page.getByTestId('roll-candidates-trigger').click()
    await expect(poolRows).toHaveCount(2)
    await expect(page.getByTestId('shuffle-queue-error')).not.toBeVisible()

    // One whole-queue shuffle POST and one authoritative pool refresh —
    // a refresh of the already-resolved session, so the read-only GET alone
    // (#4276). The retired explicit pool refetch after the mutation
    // used to spend a second refresh (POST /v2/readingSessions + GET
    // eligible-pool refresh).
    expect(ledger.count('POST', '/api/v2/queue-orders') - before.orders).toBe(1)
    expect(ledger.count('GET', '/api/v2/roll/eligible-issue-ids') - before.eligible).toBe(1)
    expect(ledger.count('POST', '/api/v2/readingSessions') - before.sessionPost).toBe(0)
  })
})
