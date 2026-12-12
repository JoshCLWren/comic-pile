/**
 * Issue #6671 — the phone winning Rate stage owns the one Back to queue
 * control.
 *
 * Below the `md` breakpoint the existing action is placed over the winning
 * cover on the Rate stage, where #6663 can put a scrim behind it, instead of
 * in `RollHeader` above the workspace. The action itself never changes: same
 * callback, destination and accessible name, exactly one control exposed at
 * any width, and the artwork rectangle must not move when the control swaps
 * between the two renderings. Desktop and manual Rate keep the header action.
 *
 * Deterministic Roll API fixtures only; no owner data or external service.
 */
import { expect, type Locator, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures } from './rollTransitionFixtures'

const PHONE = { width: 390, height: 844 }
const DESKTOP = { width: 1440, height: 900 }

type Box = { x: number; y: number; width: number; height: number }

/**
 * Document-space box: a scroll during an interaction must never be able to
 * fake a moving cover.
 */
async function documentBox(locator: Locator): Promise<Box> {
  return locator.evaluate((element) => {
    const rect = element.getBoundingClientRect()
    return {
      x: Math.round(rect.x + window.scrollX),
      y: Math.round(rect.y + window.scrollY),
      width: Math.round(rect.width),
      height: Math.round(rect.height),
    }
  })
}

/** The one Rate artwork rectangle: art, workspace, stage and content share it. */
async function artworkGeometry(page: Page) {
  const [art, workspace, stage, content] = await Promise.all([
    documentBox(page.getByTestId('roll-rate-art')),
    documentBox(page.getByTestId('roll-workspace')),
    documentBox(page.locator('.roll-rate-stage')),
    documentBox(page.getByTestId('rating-view-top')),
  ])
  return { art, workspace, stage, content }
}

/** Install fixtures, roll once, and wait for the canonical Rate workspace. */
async function rollIntoRate(page: Page, viewport: { width: number; height: number }) {
  await installFixtures(page, { die: 6, winner: 4, providerCovers: true })
  await page.setViewportSize(viewport)
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('main-die-3d')).toBeVisible()
  await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
  await page.getByTestId('main-die-3d').click()
  await expect(page.locator('.roll-rate-stage')).toBeVisible({ timeout: 15000 })
  // Geometry is measured after the decorative transport has left the stage.
  await expect(page.locator('.roll-cover-flight')).toHaveCount(0)
}

test.describe('Rate Back control placement (#6671)', () => {
  test('phone winning Rate exposes one Back control over the cover and it opens Queue', async ({
    page,
  }) => {
    await rollIntoRate(page, PHONE)

    const headerBack = page.getByTestId('roll-back-to-queue')
    const coverBack = page.getByTestId('roll-rate-back-to-queue')

    // Exactly one Back control is exposed at 390 px: role queries skip the
    // display:none header copy, and the stage copy is the live action.
    await expect(page.getByRole('button', { name: 'Back to queue' })).toHaveCount(1)
    await expect(headerBack).toBeHidden()
    await expect(coverBack).toBeVisible()

    // The control sits on the winning cover and is out of flow, so it can
    // never push or resize the artwork rectangle.
    await expect(coverBack).toHaveCSS('position', 'absolute')
    const before = await artworkGeometry(page)
    expect(before.art).not.toBeNull()
    expect(before.art).toEqual(before.workspace)
    expect(before.art).toEqual(before.stage)
    expect(before.art).toEqual(before.content)

    const control = await documentBox(coverBack)
    expect(control.x).toBeGreaterThanOrEqual(before.art.x)
    expect(control.y).toBeGreaterThanOrEqual(before.art.y)
    expect(control.x + control.width).toBeLessThanOrEqual(before.art.x + before.art.width)
    expect(control.y + control.height).toBeLessThanOrEqual(before.art.y + before.art.height)

    // Using the control never moves the cover.
    await coverBack.focus()
    expect(await artworkGeometry(page)).toEqual(before)

    // The existing action still opens Queue and takes the reader off Roll.
    await coverBack.click()
    await expect(page).toHaveURL(/\/queue$/)
    await expect(page.locator('.roll-rate-stage')).toHaveCount(0)
  })

  test('desktop winning Rate keeps the Back control in the header', async ({ page }) => {
    await rollIntoRate(page, DESKTOP)

    const headerBack = page.getByTestId('roll-back-to-queue')
    const coverBack = page.getByTestId('roll-rate-back-to-queue')
    await expect(headerBack).toBeVisible()
    await expect(coverBack).toBeHidden()
    await expect(page.getByRole('button', { name: 'Back to queue' })).toHaveCount(1)

    // The header action never touched the artwork rectangle (#6638 contract).
    const geometry = await artworkGeometry(page)
    expect(geometry.art).not.toBeNull()
    expect(geometry.art).toEqual(geometry.workspace)
    expect(geometry.art).toEqual(geometry.stage)

    await headerBack.click()
    await expect(page).toHaveURL(/\/queue$/)
    await expect(page.locator('.roll-rate-stage')).toHaveCount(0)
  })

  test('manual Rate keeps the header Back control at phone width', async ({ page }) => {
    await installFixtures(page, {
      die: 6,
      winner: 1,
      emptyEligibility: true,
      missingArt: true,
      manualThread: { id: 31, title: 'Manual Only Comic' },
    })
    await page.setViewportSize(PHONE)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('button', { name: 'Pick manually', exact: true }).first()).toBeVisible()

    await page.getByRole('button', { name: 'Pick manually', exact: true }).first().click()
    const picker = page.getByRole('dialog', { name: 'Pick manually' })
    await picker.getByRole('combobox', { name: 'Series' }).fill('Manual Only Comic')
    await picker.getByRole('option', { name: /Manual Only Comic/ }).click()
    await picker.getByRole('button', { name: 'Open issue card' }).click()

    const sheet = page.getByTestId('roll-candidate-actions-modal')
    await expect(sheet).toBeVisible()
    await sheet.getByRole('button', { name: 'Read in the reader' }).click()
    await expect(page.getByTestId('manual-rating-workspace')).toBeVisible()

    // Manual (non-winning) Rate is untouched: no cover copy of the action and
    // exactly one exposed control, still the header's.
    await expect(page.getByTestId('roll-rate-back-to-queue')).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Back to queue' })).toHaveCount(1)
    await expect(page.getByTestId('roll-back-to-queue')).toBeVisible()
  })
})
