/**
 * Issue #4350: browser-owned Roll pending selection.
 *
 * The retired `GET /api/v2/roll/bootstrap` and `POST /api/v2/readingSessions`
 * must never appear in a real Roll flow. Pending is an exact browser selection:
 * it survives a reload, is cleared by a committed rate of that same issue, and
 * a cancel clears it without any server call.
 */
import { expect, type Page, type Response } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, startRequestLedger } from './helpers'

/** Wait on the state-changing response, not a padded assertion timeout. */
function waitForRollOffer(page: Page): Promise<Response> {
  return page.waitForResponse((response) =>
    new URL(response.url()).pathname === '/api/v2/roll/offer'
    && response.request().method() === 'POST')
}

function waitForRateCommit(page: Page): Promise<Response> {
  return page.waitForResponse((response) =>
    response.url().includes('/api/v2/issues/')
    && response.request().method() === 'PATCH')
}

interface RetiredRequestCounts {
  bootstrap: number
  sessionPost: number
}

function retiredRequestCounts(
  ledger: { count: (method: string, path: string) => number },
): RetiredRequestCounts {
  return {
    bootstrap: ledger.count('GET', '/api/v2/roll/bootstrap'),
    sessionPost: ledger.count('POST', '/api/v2/readingSessions'),
  }
}

test.describe('Issue #4350: browser-owned Roll pending', () => {
  test('Roll → reload → Rate → next Roll uses no retired request', async ({
    freshUserPage,
  }) => {
    const page = freshUserPage
    await createThread(page, {
      title: 'Browser Pending Series',
      format: 'Comic',
      issues_remaining: 3,
      total_issues: 3,
    })
    // A second mapped face keeps the die usable after the first issue is rated.
    await createThread(page, {
      title: 'Browser Pending Follow-up',
      format: 'Comic',
      issues_remaining: 3,
      total_issues: 3,
    })
    const ledger = startRequestLedger(page)
    await gotoRollPage(page)

    const firstOffer = waitForRollOffer(page)
    await page.locator('#main-die-3d').click()
    expect((await firstOffer).ok()).toBeTruthy()
    await expect(page.locator('#rating-input')).toBeVisible()

    // Reload restores the exact pending selection from browser storage.
    await page.reload()
    await expect(page.locator('#rating-input')).toBeVisible()

    await page.locator('#rating-input').evaluate((el, value) => {
      // SAFETY: Playwright passes a generic Element; the rating input is an <input>.
      (el as HTMLInputElement).value = value
      el.dispatchEvent(new Event('input', { bubbles: true }))
      el.dispatchEvent(new Event('change', { bubbles: true }))
    }, '4')
    const rated = waitForRateCommit(page)
    await page.getByTestId('save-and-continue').click()
    expect((await rated).ok()).toBeTruthy()
    await expect(page.locator('#main-die-3d')).toBeVisible()

    // A second roll works after the committed rate; neither retired operation
    // was used on either pass.
    const secondOffer = waitForRollOffer(page)
    await page.locator('#main-die-3d').click()
    expect((await secondOffer).ok()).toBeTruthy()
    await expect(page.locator('#rating-input')).toBeVisible()
    expect(retiredRequestCounts(ledger)).toEqual({ bootstrap: 0, sessionPost: 0 })
  })

  test('cancel clears pending without a dismiss or bootstrap request', async ({
    freshUserPage,
  }) => {
    const page = freshUserPage
    await createThread(page, {
      title: 'Cancel Pending Series',
      format: 'Comic',
      issues_remaining: 2,
      total_issues: 2,
    })
    await createThread(page, {
      title: 'Cancel Pending Follow-up',
      format: 'Comic',
      issues_remaining: 2,
      total_issues: 2,
    })
    const ledger = startRequestLedger(page)
    await gotoRollPage(page)
    const offer = waitForRollOffer(page)
    await page.locator('#main-die-3d').click()
    expect((await offer).ok()).toBeTruthy()
    await expect(page.locator('#rating-input')).toBeVisible()

    const before = retiredRequestCounts(ledger)
    await page.getByRole('button', { name: 'Cancel roll', exact: true }).click()
    await expect(page.locator('#main-die-3d')).toBeVisible()
    expect(retiredRequestCounts(ledger)).toEqual(before)

    // Reload must not rehydrate a cancelled selection.
    await page.reload()
    await expect(page.locator('#main-die-3d')).toBeVisible()
  })
})
