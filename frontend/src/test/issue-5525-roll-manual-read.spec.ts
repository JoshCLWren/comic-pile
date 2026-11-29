/**
 * P0 #5525: Intentional manual reading is separate from random Roll offers.
 * These authenticated Chromium paths run with real Rust APIs and test users.
 */
import { test, expect } from './fixtures'
import { createThread, gotoRollPage, rollPoolThreadByTitle } from './helpers'

test.describe('P0 #5525 Roll manual selection', () => {
  test('Read Now from a die face opens an exact owned issue with no pending offer write', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 1760, height: 850 })
    const title = 'Manual Roll Face'
    await createThread(page, {
      title,
      format: 'Comic',
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(page)
    const rollRequests: string[] = []
    page.on('request', (request) => {
      if (request.method() === 'GET') return
      const path = new URL(request.url()).pathname
      if (path.includes('set-pending') || path.includes('/roll/offers') || (request.method() === 'PATCH' && path.includes('/issues/'))) {
        rollRequests.push(`${request.method()} ${path}`)
      }
    })

    await rollPoolThreadByTitle(page, title).click()
    const actions = page.getByRole('dialog')
    await expect(actions).toBeVisible()
    // The die face opens the shared exact-issue action surface. The full-page
    // manual reader requires a second, explicit Read Now action (#5525, #6032).
    await actions.getByRole('button', { name: /^Read now$/i }).click()
    const manualCard = page.getByTestId('direct-read-issue-panel')
    await expect(manualCard).toBeVisible()
    await expect(page.getByTestId('roll-workspace').getByTestId('rating-pillars-grid')).toBeVisible()
    await expect(manualCard.getByTestId('comic-header-title')).toContainText(title)
    await expect(manualCard.getByTestId('comic-header-title')).toContainText('#1')
    await expect(page.getByRole('dialog')).toHaveCount(0)
    await expect(manualCard.getByRole('slider')).toBeVisible()
    await manualCard.getByRole('button', { name: 'Cancel reading' }).click()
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
      format: 'Comic',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    const disallowed: string[] = []
    page.on('request', (request) => {
      if (request.method() === 'GET') return
      const path = new URL(request.url()).pathname
      if (path.includes('set-pending') || path.includes('/roll/offers')) {
        disallowed.push(path)
      }
    })

    await page.getByRole('button', { name: 'Pick manually', exact: true }).click()
    const picker = page.getByRole('dialog', { name: 'Pick manually' })
    await picker.getByRole('combobox', { name: 'Series' }).fill(title)
    await picker.getByRole('option', { name: new RegExp(title) }).click()
    await picker.getByRole('button', { name: 'Open issue card' }).click()
    const actions = page.getByRole('dialog', { name: new RegExp(title) })
    await expect(actions).toBeVisible()
    await actions.getByRole('button', { name: /^Read now$/i }).click()
    const card = page.getByTestId('direct-read-issue-panel')
    await expect(card.getByTestId('comic-header-title')).toContainText('#1')
    await expect(card.getByTestId('rating-pillars-grid')).toBeVisible()
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true)
    await card.getByRole('button', { name: 'Choose another owned issue' }).click()
    const chooser = page.getByTestId('direct-read-issue-picker')
    await chooser.getByRole('button', { name: `${title} #2 (unread)` }).click()
    await expect(card.getByTestId('comic-header-title')).toContainText('#2')
    await expect(page.getByRole('dialog')).toHaveCount(0)
    const directWrite = page.waitForResponse((response) => response.request().method() === 'PATCH' && /\/api\/v2\/issues\/\d+$/.test(new URL(response.url()).pathname))
    await card.getByRole('button', { name: 'Mark read & save' }).click()
    const saved = await directWrite
    expect(saved.ok()).toBeTruthy()
    expect(saved.request().postDataJSON()).toMatchObject({ source: 'direct', status: 'read' })
    expect(await saved.json()).toMatchObject({ issue: { issue_number: '2', status: 'read' } })
    await expect(card).toHaveCount(0)
    expect(disallowed).toEqual([])
  })
})
