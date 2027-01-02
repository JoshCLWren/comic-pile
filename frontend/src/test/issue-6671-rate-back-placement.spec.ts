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
import { chooseRollMoreAction } from './rollMoreActions'

// #7411 reports the overlap at the phone diagnostic viewport (375x622).
const PHONE = { width: 375, height: 622 }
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

/**
 * The one Rate artwork rectangle is `art`, and it fills `workspace` (#6638).
 * `stage`/`content` are the rating region inside it: the pool strip below the
 * stage belongs to the workspace too (it reserves the phone navigation
 * clearance), so it is deliberately outside the stage but inside the cover.
 */
async function artworkGeometry(page: Page) {
  const [art, workspace, stage, content] = await Promise.all([
    documentBox(page.getByTestId('roll-rate-art')),
    documentBox(page.getByTestId('roll-workspace')),
    documentBox(page.locator('.roll-rate-stage')),
    documentBox(page.getByTestId('rating-view-top')),
  ])
  return { art, workspace, stage, content }
}

/** `inner` lies fully inside `outer`; the cover bounds never clip the stage. */
function expectContained(inner: Box, outer: Box) {
  expect(inner.x).toBeGreaterThanOrEqual(outer.x)
  expect(inner.y).toBeGreaterThanOrEqual(outer.y)
  expect(inner.x + inner.width).toBeLessThanOrEqual(outer.x + outer.width)
  expect(inner.y + inner.height).toBeLessThanOrEqual(outer.y + outer.height)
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
    // The winner is offered before its rating form (#7772).
    await page.getByTestId('read-offer').click()
    await expect(page.getByTestId('comic-cover')).toBeVisible()

    const headerBack = page.getByTestId('roll-back-to-queue')
    const coverBack = page.getByTestId('roll-rate-back-to-queue')

    // Exactly one Back control is exposed at 375 px: role queries skip the
    // display:none header copy, and the stage copy is the live action.
    await expect(page.getByRole('button', { name: 'Go to My Comics' })).toHaveCount(1)
    await expect(headerBack).toBeHidden()
    await expect(coverBack).toBeVisible()

    // The control sits on the winning cover and is out of flow, so it can
    // never push or resize the artwork rectangle.
    await expect(coverBack).toHaveCSS('position', 'absolute')
    const before = await artworkGeometry(page)
    expect(before.art).toEqual(before.workspace)
    expect(before.stage).toEqual(before.content)
    expectContained(before.stage, before.art)

    const control = await documentBox(coverBack)
    expectContained(control, before.art)

    // #7411: the ComicPillar issue cover must not sit under the control.
    // The rating content reserves the control's phone footprint, so the
    // cover starts below it and every point on the control hits the button.
    const cover = await documentBox(page.getByTestId('comic-cover'))
    const intersects =
      control.x < cover.x + cover.width &&
      control.x + control.width > cover.x &&
      control.y < cover.y + cover.height &&
      control.y + control.height > cover.y
    expect(intersects, 'the comic cover must not overlap the Back control').toBe(false)
    for (const fraction of [0.05, 0.5, 0.95]) {
      const hit = await page.evaluate(
        ({ x, y }) => {
          const element = document.elementFromPoint(x, y)
          return element?.closest('[data-testid="roll-rate-back-to-queue"]') != null
        },
        { x: control.x + control.width * fraction, y: control.y + control.height / 2 },
      )
      expect(hit, `the Back control must be hit at ${fraction}`).toBe(true)
    }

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
    await expect(page.getByRole('button', { name: 'Go to My Comics' })).toHaveCount(1)

    // The header action never touched the artwork rectangle (#6638 contract).
    const geometry = await artworkGeometry(page)
    expect(geometry.art).toEqual(geometry.workspace)
    expect(geometry.stage).toEqual(geometry.content)
    expectContained(geometry.stage, geometry.art)

    await headerBack.click()
    await expect(page).toHaveURL(/\/queue$/)
    await expect(page.locator('.roll-rate-stage')).toHaveCount(0)
  })

  test('manual Rate mirrors the winning Rate placement at phone width', async ({ page }) => {
    await installFixtures(page, {
      die: 6,
      winner: 1,
      emptyEligibility: true,
      missingArt: true,
      manualThread: { id: 31, title: 'Manual Only Comic' },
    })
    await page.setViewportSize(PHONE)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await chooseRollMoreAction(page, 'Pick manually')
    const picker = page.getByRole('dialog', { name: 'Pick manually' })
    await picker.getByRole('combobox', { name: 'Series' }).fill('Manual Only Comic')
    await picker.getByRole('option', { name: /Manual Only Comic/ }).click()
    await picker.getByRole('button', { name: 'Open issue card' }).click()

    const sheet = page.getByTestId('roll-candidate-actions-modal')
    await expect(sheet).toBeVisible()
    await sheet.getByRole('button', { name: 'Read now' }).click()
    await expect(page.getByTestId('manual-rating-workspace')).toBeVisible()

    // The manual selection now presents the same workspace as a rolled result
    // (#8285), cover art included, so the phone Back control sits on the
    // stage's cover and the header copy is display-only below `md` — exactly
    // one exposed control at any width, same as the winning Rate.
    await expect(page.getByTestId('roll-rate-back-to-queue')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Go to My Comics' })).toHaveCount(1)
    await expect(page.getByTestId('roll-back-to-queue')).toBeHidden()
  })
})
