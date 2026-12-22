import { expect, test } from './fixtures'
import type { Page } from '@playwright/test'
import { openRollPage } from './rollStageFixtures'

const VIEWPORTS = [
  { name: 'phone-390x700', width: 390, height: 700 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

async function openCandidatesAndSheet(page: Page) {
  await page.getByTestId('roll-candidates-trigger').click()
  await expect(page.getByTestId('roll-candidates-dialog')).toBeVisible()
  await page.getByRole('button', { name: /Die face 1:/ }).first().click()
  await expect(page.getByTestId('roll-candidate-actions-modal')).toBeVisible()
}

for (const viewport of VIEWPORTS) {
  test(`Roll layers close one step at a time with Back and Forward at ${viewport.name}`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await openRollPage(page, { width: viewport.width, height: viewport.height })

    // Measure only navigations caused by layer changes, not the initial load.
    let frameNavigations = 0
    page.on('framenavigated', () => {
      frameNavigations++
    })

    const candidatesTrigger = page.getByTestId('roll-candidates-trigger')
    const candidatesDialog = page.getByTestId('roll-candidates-dialog')
    const sheet = page.getByTestId('roll-candidate-actions-modal')

    // Every layer opens on the same URL: no document navigation.
    await expect(candidatesTrigger).toBeVisible()

    // Open Candidates, open the sheet, Back closes only the sheet.
    await openCandidatesAndSheet(page)
    await expect(page).toHaveURL('/')

    await page.goBack()
    await expect(sheet).toHaveCount(0)
    await expect(candidatesDialog).toBeVisible()
    await expect(page).toHaveURL('/')

    // Forward reopens the exact layer Back closed (the sheet, not the drawer).
    await page.goForward()
    await expect(sheet).toBeVisible()
    await expect(candidatesDialog).toBeVisible()
    await expect(page).toHaveURL('/')

    // Back again closes the sheet, and Back once more closes the drawer.
    await page.goBack()
    await expect(sheet).toHaveCount(0)
    await expect(candidatesDialog).toBeVisible()
    await page.goBack()
    await expect(candidatesDialog).toHaveCount(0)
    await expect(page).toHaveURL('/')

    // Closing with the close button consumes the sheet entry: Back then
    // closes the drawer instead of doing nothing.
    await openCandidatesAndSheet(page)
    await sheet.getByRole('button', { name: 'Close modal' }).click()
    await expect(sheet).toHaveCount(0)
    await expect(candidatesDialog).toBeVisible()
    await page.goBack()
    await expect(candidatesDialog).toHaveCount(0)
    await expect(page).toHaveURL('/')

    // Tapping outside the sheet closes only the sheet, and Back then closes
    // the drawer with no dead press.
    await openCandidatesAndSheet(page)
    await page.click('body', { position: { x: viewport.width / 4, y: viewport.height / 4 } })
    await expect(sheet).toHaveCount(0)
    await expect(candidatesDialog).toBeVisible()
    await page.goBack()
    await expect(candidatesDialog).toHaveCount(0)
    await expect(page).toHaveURL('/')

    // Escape closes the sheet, and Back then closes the drawer.
    await openCandidatesAndSheet(page)
    await page.keyboard.press('Escape')
    await expect(sheet).toHaveCount(0)
    await expect(candidatesDialog).toBeVisible()
    await page.goBack()
    await expect(candidatesDialog).toHaveCount(0)
    await expect(page).toHaveURL('/')

    // No layer change may reload the page: no full-frame navigation may fire.
    expect(frameNavigations).toBe(0)
  })

  test(`Escape then Back has no dead press and Back after the reader leaves Roll at ${viewport.name}`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await openRollPage(page, { width: viewport.width, height: viewport.height })

    const candidatesDialog = page.getByTestId('roll-candidates-dialog')
    const sheet = page.getByTestId('roll-candidate-actions-modal')
    const reader = page.getByTestId('direct-read-issue-panel')

    // Escape closes the sheet and its entry; Back closes the drawer and leaves
    // Roll at the base entry rather than consuming a stale sheet entry.
    await openCandidatesAndSheet(page)
    await page.keyboard.press('Escape')
    await expect(sheet).toHaveCount(0)
    await expect(candidatesDialog).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(candidatesDialog).toHaveCount(0)
    await page.goBack()
    await expect(page).not.toHaveURL('/')

    await page.goForward()
    await expect(page).toHaveURL('/')
    await expect(page.getByTestId('roll-candidates-trigger')).toBeVisible()

    // Opening the reader clears the drawer and sheet, and Back closes only the
    // reader. The next Back leaves Roll instead of consuming their stale entries.
    await openCandidatesAndSheet(page)
    await sheet.getByRole('button', { name: 'Read in the reader' }).first().click()
    await expect(reader).toBeVisible()
    await expect(candidatesDialog).toHaveCount(0)
    await expect(sheet).toHaveCount(0)

    await page.goBack()
    await expect(reader).toHaveCount(0)
    await expect(candidatesDialog).toHaveCount(0)
    await expect(sheet).toHaveCount(0)
    await expect(page).toHaveURL('/')

    await page.goBack()
    await expect(page).not.toHaveURL('/')
    await expect(reader).toHaveCount(0)

    // Forward returns to Roll with no layer left open.
    await page.goForward()
    await expect(page).toHaveURL('/')
    await expect(page.getByTestId('roll-candidates-trigger')).toBeVisible()
    await expect(candidatesDialog).toHaveCount(0)
    await expect(sheet).toHaveCount(0)
    await expect(reader).toHaveCount(0)
  })

  test(`Edit from the candidate sheet stays on the thread and Back returns to Roll at ${viewport.name}`, async ({ page }) => {
    await page.setViewportSize(viewport)
    await openRollPage(page, { width: viewport.width, height: viewport.height })

    await openCandidatesAndSheet(page)
    await page.getByTestId('roll-candidate-actions-modal').getByRole('button', { name: 'Edit Series' }).click()

    // Closing the sheet consumes its history entry before the route change, so
    // the reader stays on the edit page instead of being bounced back to Roll.
    await expect(page).toHaveURL(/\/thread\/1$/)
    await expect(page.getByRole('heading', { name: /edit series/i })).toBeVisible()
    await expect(page).toHaveURL(/\/thread\/1$/)

    await page.goBack()
    await expect(page).toHaveURL('/')
    await expect(page.getByTestId('roll-candidates-trigger')).toBeVisible()
    await expect(page.getByTestId('roll-candidate-actions-modal')).toHaveCount(0)
  })
}
