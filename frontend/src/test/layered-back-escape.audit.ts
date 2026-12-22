import { expect, test } from './fixtures'
import type { Page } from '@playwright/test'
import { openRollPage } from './rollStageFixtures'

const VIEWPORTS = [
  { name: 'phone-390x700', width: 390, height: 700 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

for (const viewport of VIEWPORTS) {
  test(`Roll layers close one step at a time with Back and Escape at ${viewport.name}`, async ({ page }) => {
    await page.setViewportSize(viewport)
    let frameNavigations = 0
    page.on('framenavigated', () => {
      frameNavigations++
    })

    await openRollPage(page, { width: viewport.width, height: viewport.height })

    const candidatesTrigger = page.getByTestId('roll-candidates-trigger')
    const candidatesDialog = page.getByTestId('roll-candidates-dialog')
    const sheet = page.getByTestId('roll-candidate-actions-modal')
    const reader = page.getByTestId('direct-read-issue-panel')

    // Every layer opens on the same URL: no document navigation.
    await expect(candidatesTrigger).toBeVisible()

    // ------------------------------------------------------------------
    // Open Candidates, open the sheet, Back closes only the sheet.
    // ------------------------------------------------------------------
    await candidatesTrigger.click()
    await expect(candidatesDialog).toBeVisible()
    await expect(page).toHaveURL('/')

    // Open the candidate sheet on top of the drawer (drawer stays open).
    await page.getByRole('button', { name: /Die face 1:/ }).first().click()
    await expect(sheet).toBeVisible()
    await expect(candidatesDialog).toBeVisible()

    // Back closes only the top layer (the sheet); the drawer stays and the URL
    // is unchanged.
    await page.goBack()
    await expect(sheet).toHaveCount(0)
    await expect(candidatesDialog).toBeVisible()
    await expect(page).toHaveURL('/')

    // Back again closes the drawer, still on Roll.
    await page.goBack()
    await expect(candidatesDialog).toHaveCount(0)

    // ------------------------------------------------------------------
    // Open the sheet, open the reader, Back closes the reader and leaves Roll
    // with the drawer and sheet closed.
    // ------------------------------------------------------------------
    await candidatesTrigger.click()
    await expect(candidatesDialog).toBeVisible()
    await page.getByRole('button', { name: /Die face 1:/ }).first().click()
    await expect(sheet).toBeVisible()
    await sheet.getByRole('button', { name: 'Read in the reader' }).first().click()
    await expect(reader).toBeVisible()
    await expect(candidatesDialog).toHaveCount(0)
    await expect(sheet).toHaveCount(0)

    await page.goBack()
    await expect(reader).toHaveCount(0)
    await expect(candidatesDialog).toHaveCount(0)
    await expect(sheet).toHaveCount(0)
    await expect(page).toHaveURL('/')

    // ------------------------------------------------------------------
    // Escape closes only the top layer: sheet, then drawer.
    // ------------------------------------------------------------------
    await candidatesTrigger.click()
    await expect(candidatesDialog).toBeVisible()
    await page.getByRole('button', { name: /Die face 1:/ }).first().click()
    await expect(sheet).toBeVisible()

    await page.keyboard.press('Escape')
    await expect(sheet).toHaveCount(0)
    await expect(candidatesDialog).toBeVisible()

    await page.keyboard.press('Escape')
    await expect(candidatesDialog).toHaveCount(0)

    // ------------------------------------------------------------------
    // Tapping outside the sheet closes only the sheet, leaving the drawer.
    // ------------------------------------------------------------------
    await candidatesTrigger.click()
    await expect(candidatesDialog).toBeVisible()
    await page.getByRole('button', { name: /Die face 1:/ }).first().click()
    await expect(sheet).toBeVisible()
    await expect(candidatesDialog).toBeVisible()

    // The sheet's backdrop surrounds the panel; clicking it dismisses only the
    // top layer. Aim above the bottom sheet / dialog panel on the backdrop.
    const { width, height } = viewport
    await page.click('body', { position: { x: width / 4, y: height / 4 } })
    await expect(sheet).toHaveCount(0)
    await expect(candidatesDialog).toBeVisible()

    // No layer change may reload the page: no full-frame navigation may fire.
    expect(frameNavigations).toBe(0)
  })
}
