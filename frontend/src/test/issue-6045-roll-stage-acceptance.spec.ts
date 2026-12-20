/**
 * Issue #6045 — state, chrome-variant and compact-control acceptance.
 *
 * Companion to `issue-6045-roll-stage-geometry.spec.ts`. Every case uses the
 * bounded fixtures in `rollStageFixtures.ts`: no owner reading history is read
 * or written and no production API is contacted.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { openRollCandidates } from './rollCandidates'
import {
  DICE,
  FIXTURE_COVER_URL,
  installFixtures,
  openRollPage,
  selectDie,
} from './rollStageFixtures'
import { chooseRollMoreAction, rollMoreActionsTrigger } from './rollMoreActions'

async function expectNoPageOverflow(page: import('@playwright/test').Page) {
  const overflow = await page.evaluate(() => {
    const root = document.getElementById('root')
    return { width: root?.scrollWidth ?? 0, height: root?.scrollHeight ?? 0 }
  })
  const viewport = page.viewportSize()
  expect(overflow.width).toBeLessThanOrEqual((viewport?.width ?? 0) + 1)
  expect(overflow.height).toBeLessThanOrEqual((viewport?.height ?? 0) + 1)
}

const STATES = [
  { name: 'full pool', options: {}, faces: 6 },
  { name: 'partial pool', options: { eligibleCount: 3 }, faces: 3 },
  { name: 'one face', options: { eligibleCount: 1 }, faces: 1 },
] as const

for (const viewport of [
  { name: 'desktop', width: 1440, height: 900 },
  { name: 'mobile', width: 390, height: 844 },
]) {
  for (const state of STATES) {
    test(`${state.name} keeps the die stage and compact controls at ${viewport.name}`, async ({ page }) => {
      const selectedDie = { value: 6 }
      await openRollPage(page, viewport, selectedDie, state.options)
      await expect(page.getByTestId('roll-candidates-trigger')).toContainText(`Candidates (${state.faces})`)
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await expect(page.locator('#main-die-3d')).toHaveCount(1)
      // #6939: the idle secondary actions share one More Roll actions menu.
      await expect(rollMoreActionsTrigger(page)).toBeVisible()
      await expect(page.getByRole('button', { name: /shuffle queue|pick manually/i })).toHaveCount(0)

      // Selecting a face opens the shared action surface, never an inline board.
      await openRollCandidates(page)
      await expect(page.getByTestId('roll-candidates-dialog').locator('[data-roll-face]')).toHaveCount(state.faces)
      await page.keyboard.press('Escape')

      await expectNoPageOverflow(page)
    })
  }

  test(`one visible pool count before a delayed offer at ${viewport.name}`, async ({ page }) => {
    await openRollPage(page, viewport, { value: 6 }, { eligibleCount: 3 })
    const status = page.getByTestId('roll-status-line')
    await expect(status.getByText('3 comics in the pool', { exact: true })).toBeVisible()
    const candidates = page.getByTestId('roll-candidates-trigger')
    await expect(candidates).toHaveAccessibleName('Candidates (3)')
    await expect(candidates.locator('.sr-only')).toHaveText('(3)')

    const details = status.getByText('Pool details', { exact: true })
    const faces = status.getByText('3 of 6 faces in play', { exact: true })
    await expect(faces).toBeHidden()
    await details.click()
    await expect(faces).toBeVisible()
    await details.click()
    await expect(faces).toBeHidden()

    await page.route('**/api/v2/roll/offer', async (route) => {
      if (route.request().method() === 'POST') {
        // Hold only the offer response so the video shows the actual wait.
        await new Promise<void>((resolve) => setTimeout(resolve, 2000))
      }
      await route.fallback()
    })
    const response = page.waitForResponse((res) =>
      res.url().endsWith('/api/v2/roll/offer') && res.request().method() === 'POST',
    )
    await page.locator('#main-die-3d').click()
    expect((await response).ok()).toBe(true)
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
  })

  test(`empty pool keeps recovery reachable at ${viewport.name}`, async ({ page }) => {
    const selectedDie = { value: 6 }
    await installFixtures(page, selectedDie, {
      rollableCount: 0,
      eligibleCount: 0,
      poolReason: 'all_out_of_pool',
    })
    await page.setViewportSize(viewport)
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('heading', { name: 'Roll', level: 1 })).toBeVisible()
    // Recovery is the only roll surface in an empty pool; it must be reachable
    // without a hidden or clipped control.
    await expect(page.getByText('No series are in play')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Go to Queue' })).toBeVisible()
    await expect(page.getByTestId('roll-stage')).toHaveCount(0)
    const overflow = await page.evaluate(() => ({
      width: document.getElementById('root')?.scrollWidth ?? 0,
      height: document.getElementById('root')?.scrollHeight ?? 0,
    }))
    expect(overflow.width).toBeLessThanOrEqual(viewport.width + 1)
    // Empty states are not required to fit one viewport, but the page must
    // scroll naturally instead of hiding recovery (#6045 contract).
    expect(overflow.height).toBeGreaterThan(0)
  })
}

test('long labels and missing covers never clip the identity or overflow the page', async ({ page }) => {
  const selectedDie = { value: 6 }
  await openRollPage(
    page,
    { width: 320, height: 568 },
    selectedDie,
    { longTitle: true, coverUrl: FIXTURE_COVER_URL },
  )
  const caption = page.getByTestId('roll-dice-caption')
  await expect(caption).toBeVisible()
  // The exact issue number survives the truncated title (#6177).
  await expect(caption.locator('.roll-dice-caption-issue')).toHaveText('#1')
  const title = caption.locator('.roll-dice-caption-title-text')
  await expect(title).toBeVisible()
  const truncated = await title.evaluate((element) => element.scrollWidth > element.clientWidth)
  expect(truncated).toBe(true)
  await expectNoPageOverflow(page)

  await page.setViewportSize({ width: 1440, height: 900 })
  await expect(caption).toBeVisible()
  await expect(caption.locator('.roll-dice-caption-issue')).toHaveText('#1')
  await expectNoPageOverflow(page)
})

test('missing cover art keeps the hero geometry and candidates reachable', async ({ page }) => {
  const selectedDie = { value: 6 }
  await openRollPage(page, { width: 390, height: 844 }, selectedDie, { coverUrl: null })
  await expect(page.locator('#main-die-3d')).toHaveCount(1)
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Candidates (6)')
  const stage = await page.getByTestId('roll-stage').boundingBox()
  const die = await page.locator('#main-die-3d').boundingBox()
  expect(die?.width ?? 0).toBeGreaterThan(0)
  expect(die?.width ?? 0).toBeLessThanOrEqual((stage?.width ?? 0) + 1)
  expect(die?.height ?? 0).toBeLessThanOrEqual((stage?.height ?? 0) + 1)
  await expectNoPageOverflow(page)
})

for (const variant of [
  { name: 'desktop sidebar expanded', width: 1024, height: 768, collapsed: 'false' },
  { name: 'desktop sidebar collapsed', width: 1024, height: 768, collapsed: 'true' },
  { name: 'tablet sidebar', width: 768, height: 1024, collapsed: 'true' },
]) {
  test(`${variant.name} keeps the measured stage inside the shell`, async ({ page }) => {
    const selectedDie = { value: 6 }
    await openRollPage(page, { width: variant.width, height: variant.height }, selectedDie)
    if (variant.name === 'desktop sidebar collapsed') {
      await page.locator('[data-nav-toggle]').click()
    }
    const nav = page.getByRole('navigation', { name: 'Desktop navigation' })
    await expect(nav).toBeVisible()
    await expect(nav).toHaveAttribute('data-nav-collapsed', variant.collapsed)

    const stage = await page.getByTestId('roll-stage').boundingBox()
    const die = await page.locator('#main-die-3d').boundingBox()
    const main = await page.locator('main').boundingBox()
    // The die fills the limiting measured stage dimension, not a fixed width.
    const stageFit = Math.max(160, Math.min((stage?.width ?? 0) - 24, (stage?.height ?? 0) - 24 - 48))
    expect(Math.abs((die?.width ?? 0) - stageFit)).toBeLessThanOrEqual(4)
    expect((main?.x ?? 0)).toBeGreaterThanOrEqual((await nav.boundingBox())?.width ?? 0)
    await expect(page.getByTestId('roll-candidates-trigger')).toBeVisible()
    await expectNoPageOverflow(page)
  })
}

test('compact controls stay reachable and roll activation still works (A7)', async ({ page }) => {
  const selectedDie = { value: 6 }
  await openRollPage(page, { width: 1440, height: 900 }, selectedDie)

  // In-play status is visible status, not a second action.
  await expect(page.getByText('6 comics in the pool')).toBeVisible()

  // Denomination control updates the real face count.
  await selectDie(page, 8, selectedDie)
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Candidates (8)')

  // Shuffle opens its whole-queue confirmation; Escape restores the stage.
  await chooseRollMoreAction(page, 'Shuffle queue')
  const shuffleDialog = page.getByTestId('shuffle-queue-dialog')
  await expect(shuffleDialog).toBeVisible()
  await expect(shuffleDialog.getByTestId('confirm-shuffle-queue')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(shuffleDialog).toBeHidden()

  // Reset opens the scoped die selector from More Roll actions (#6939).
  await chooseRollMoreAction(page, 'Reset Dice')
  const dieDialog = page.getByRole('dialog', { name: 'Select Die' })
  await expect(dieDialog).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(dieDialog).toBeHidden()

  // Pick manually opens the approved Modal-based picker.
  await chooseRollMoreAction(page, 'Pick manually')
  const pickDialog = page.getByRole('dialog', { name: 'Pick manually' })
  await expect(pickDialog).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(pickDialog).toBeHidden()

  // The candidate picker hands off to the shared action surface without rolling.
  await openRollCandidates(page)
  await page.getByTestId('roll-candidates-dialog').locator('[data-roll-face]').first().click()
  await expect(page.getByTestId('roll-candidate-actions-modal')).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(page.getByTestId('roll-candidate-actions-modal')).toBeHidden()

  // Keyboard activation on the real button is the single Roll action.
  const die = page.locator('#main-die-3d')
  await die.focus()
  await expect(die).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1', {
    timeout: 15000,
  })
  await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
})

test('all seven denominations stay a single reachable hero on mobile touch', async ({ page }) => {
  const selectedDie = { value: 6 }
  await openRollPage(page, { width: 390, height: 844 }, selectedDie)
  for (const die of DICE) {
    await selectDie(page, die, selectedDie)
    const dieBox = await page.locator('#main-die-3d').boundingBox()
    // 44px primary touch target; the hero is far larger on a phone.
    expect(dieBox?.width ?? 0).toBeGreaterThanOrEqual(44)
    expect(dieBox?.height ?? 0).toBeGreaterThanOrEqual(44)
    await expect(page.locator('#main-die-3d')).toHaveCount(1)
  }
  // A real tap on the die is one Roll activation.
  await page.locator('#main-die-3d').click()
  await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1', {
    timeout: 15000,
  })
})
