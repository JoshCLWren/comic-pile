/**
 * P0 #5525: intentional manual reading is separate from random Roll offers.
 * #6030: Roll Read Now now uses the same full-page rating workspace as a roll.
 * These authenticated Chromium paths run with real Rust APIs and test users.
 */
import { test, expect } from './fixtures'
import { createThread, gotoRollPage, rollPoolThreadByTitle } from './helpers'

function watchOfferWrites(page: import('@playwright/test').Page): string[] {
  const writes: string[] = []
  page.on('request', (request) => {
    if (request.method() === 'GET') return
    const path = new URL(request.url()).pathname
    // The bounded card projection is a read, not an offer or issue write.
    if (path.endsWith('/issues/cards')) return
    if (
      path.includes('set-pending') ||
      path.includes('/roll/offers') ||
      (request.method() === 'PATCH' && /\/v2\/issues\/\d+/.test(path))
    ) {
      writes.push(`${request.method()} ${path}`)
    }
  })
  return writes
}

test.describe('P0 #5525 Roll manual selection', () => {
  test('Read Now opens the full-page rating workspace with no offer write', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const title = 'Manual Roll Face'
    await createThread(page, {
      title,
      format: 'Comic',
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(page)
    const writes = watchOfferWrites(page)

    await rollPoolThreadByTitle(page, title).click()
    const actionSheet = page.getByRole('dialog')
    await actionSheet.getByRole('button', { name: 'Read Now' }).click()
    await expect(page.getByTestId('rating-view-top')).toHaveAttribute('data-rating-mode', 'manual-read')
    await expect(page.getByTestId('manual-rating-stage')).toBeVisible()
    await expect(page.getByRole('dialog')).toHaveCount(0)
    const workspace = page.getByTestId('rating-view-top')
    await expect(workspace).toContainText(title)
    await expect(workspace.getByTestId('decision-card')).toBeVisible()
    await expect(workspace.getByTestId('comic-header-title')).toBeVisible()
    await expect(workspace.getByTestId('rating-die-readout')).toContainText('unchanged')

    await page.getByTestId('cancel-manual-read').click()
    await expect(page.getByTestId('rating-view-top')).toHaveCount(0)
    await expect(page).toHaveURL(/\/$/)
    expect(writes).toEqual([])
  })

  test('Pick manually enters the same workspace without generating an automatic offer', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    const title = 'Independent Manual Pick'
    await createThread(page, {
      title,
      format: 'Comic',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    const writes = watchOfferWrites(page)

    await page.getByRole('button', { name: 'Pick manually', exact: true }).click()
    const picker = page.getByRole('dialog', { name: 'Pick manually' })
    await picker.getByRole('combobox', { name: 'Series' }).fill(title)
    await picker.getByRole('option', { name: new RegExp(title) }).click()
    await picker.getByRole('button', { name: 'Open issue card' }).click()
    await expect(page.getByTestId('rating-view-top')).toHaveAttribute('data-rating-mode', 'manual-read')
    await expect(page.getByTestId('rating-view-top')).toContainText(title)
    expect(writes).toEqual([])

    await page.getByTestId('cancel-manual-read').click()
    await expect(page.getByTestId('rating-view-top')).toHaveCount(0)
    expect(writes).toEqual([])
  })
})
