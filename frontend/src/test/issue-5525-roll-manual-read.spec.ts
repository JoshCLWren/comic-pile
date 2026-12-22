/**
 * P0 #5525: Intentional manual reading is separate from random Roll offers.
 * These authenticated Chromium paths run with real Rust APIs and test users.
 */
import { test, expect } from './fixtures'
import { createThread, gotoRollPage, rollPoolThreadByTitle } from './helpers'
import { openRollCandidates } from './rollCandidates'
import { RETIRED_PENDING_HANDOFF } from './pendingOffer'
import { chooseRollMoreAction } from './rollMoreActions'

test.describe('P0 #5525 Roll manual selection', () => {
  test('Read in the reader from a candidate opens an exact owned issue with no pending offer write', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 1760, height: 850 })
    const title = 'Manual Roll Face'
    await createThread(page, {
      title,
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(page)
    const rollRequests: string[] = []
    page.on('request', (request) => {
      if (request.method() === 'GET') return
      const path = new URL(request.url()).pathname
      if (RETIRED_PENDING_HANDOFF.test(path) || path.includes('/roll/offers') || (request.method() === 'PATCH' && path.includes('/issues/'))) {
        rollRequests.push(`${request.method()} ${path}`)
      }
    })

    await openRollCandidates(page)
    await rollPoolThreadByTitle(page, title).click()
    const actionSheet = page.getByTestId('roll-candidate-actions-modal')
    await actionSheet.getByRole('button', { name: 'Read in the reader' }).click()
    const manualCard = page.getByTestId('direct-read-issue-panel')
    await expect(manualCard).toBeVisible()
    await expect(page.getByTestId('roll-workspace').getByTestId('rating-pillars-grid')).toBeVisible()
    await expect(manualCard.getByTestId('comic-header-title')).toContainText(title)
    await expect(manualCard.getByTestId('comic-header-title')).toContainText('#1')
    await expect(page.getByRole('dialog')).toHaveCount(0)
    await expect(manualCard.getByRole('slider')).toBeVisible()
    await manualCard.getByRole('button', { name: 'Back' }).click()
    await expect(manualCard).toHaveCount(0)
    expect(rollRequests).toEqual([])
    await expect(page).toHaveURL(/\/$/)
  })

  test('Pick manually opens any selected owned issue without generating an automatic offer', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 390, height: 844 })
    const title = 'Independent Manual Pick'
    await createThread(page, {
      title,
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    const disallowed: string[] = []
    page.on('request', (request) => {
      if (request.method() === 'GET') return
      const path = new URL(request.url()).pathname
      if (RETIRED_PENDING_HANDOFF.test(path) || path.includes('/roll/offers')) {
        disallowed.push(path)
      }
    })

    await chooseRollMoreAction(page, 'Pick manually')
    const picker = page.getByRole('dialog', { name: 'Pick manually' })
    await picker.getByRole('combobox', { name: 'Series' }).fill(title)
    await picker.getByRole('option', { name: new RegExp(title) }).click()
    await picker.getByRole('button', { name: 'Open issue card' }).click()
    await page
      .getByTestId('roll-candidate-actions-modal')
      .getByRole('button', { name: 'Read in the reader' })
      .click()
    const card = page.getByTestId('direct-read-issue-panel')
    await expect(card.getByTestId('comic-header-title')).toContainText('#1')
    await expect(card.getByTestId('rating-pillars-grid')).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    await card.getByRole('link', { name: 'Choose another owned issue' }).click()
    const chooser = page.getByTestId('direct-read-issue-picker')
    await chooser.getByRole('button', { name: `${title} #2 (unread)` }).click()
    await expect(card.getByTestId('comic-header-title')).toContainText('#2')
    await expect(page.getByRole('dialog')).toHaveCount(0)
    const directWrite = page.waitForResponse((response) => response.request().method() === 'PATCH' && /\/api\/v2\/issues\/\d+$/.test(new URL(response.url()).pathname))
    await card.getByRole('slider').press('ArrowRight')
    await card.getByRole('button', { name: 'Mark read and save' }).click()
    const saved = await directWrite
    expect(saved.ok()).toBeTruthy()
    expect(saved.request().postDataJSON()).toMatchObject({ source: 'direct', status: 'read' })
    expect(await saved.json()).toMatchObject({ issue: { issue_number: '2', status: 'read' } })
    await expect(card).toHaveCount(0)
    expect(disallowed).toEqual([])
  })
})
