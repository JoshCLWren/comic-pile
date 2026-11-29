/**
 * Issue #5981: Night Shift Roll presentation.
 *
 * Focused browser coverage for the production surfaces that replaced the
 * horizontal row board: the cover-first desktop board, the wraparound mobile
 * gallery, the die-only roll action, and the Rate backdrop transition.
 * These assertions target rendered behavior, not Tailwind class strings.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage, waitForRollPageReady } from './helpers'
import {
  appScrollFitsViewport,
  assertRollCockpitGeometry,
  installSyntheticSafeArea,
  readAppScrollDimensions,
} from './rollCockpitGeometry'

const COVER_DATA_URI = (() => {
  const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600"><rect width="400" height="600" fill="#9cdbe9"/></svg>'
  return `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
})()

async function setupPopulatedPhoneRoll(page: Page) {
  await page.setViewportSize({ width: 390, height: 844 })
  for (const title of ['Long comic title with an extended subtitle for wrapping', 'Gallery Beta', 'Gallery Gamma', 'Gallery Delta', 'Gallery Epsilon']) {
    await createThread(page, { title, format: 'Comic', issues_remaining: 2, total_issues: 2 })
  }
  await gotoRollPage(page)
  await waitForRollPageReady(page)
}

test.describe('Night Shift Roll (#5981)', () => {
  test('desktop board exposes every eligible face as a cover and the die is the only Roll action', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Night Shift Series',
      format: 'Comic',
      issues_remaining: 5,
      total_issues: 5,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    const die = page.locator('#main-die-3d')
    await expect(die).toBeVisible()
    await expect(die).toHaveAttribute('title', 'Click to roll')
    await expect(page.getByRole('button', { name: /^begin$/i })).toHaveCount(0)

    const covers = page.locator('[data-roll-face][role="button"]')
    expect(await covers.count()).toBeGreaterThan(0)
    await expect(covers.first()).toBeVisible()

    // The die sits inside the middle row, between the flanking covers.
    const middleRow = page.locator('.roll-cover-row-middle')
    await expect(middleRow).toBeVisible()
    expect(await middleRow.locator('#main-die-3d').count()).toBe(1)
  })

  test('rolling opens the existing Rate experience with opaque controls over the artwork', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await createThread(page, {
      title: 'Night Shift Result',
      format: 'Comic',
      issues_remaining: 3,
      total_issues: 3,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    await expect(page.getByRole('button', { name: /mark read/i }).first()).toBeVisible()
    // Rate metadata and actions are never painted through the scrim.
    await expect(page.locator('.roll-rate-stage')).toBeVisible()
  })

  test('mobile gallery wraps with a live counter and the die stays above it', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 390, height: 844 })
    await createThread(page, {
      title: 'Gallery Alpha',
      format: 'Comic',
      issues_remaining: 2,
      total_issues: 2,
    })
    await createThread(page, {
      title: 'Gallery Beta',
      format: 'Comic',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    const gallery = page.getByTestId('roll-mobile-gallery')
    await expect(gallery).toBeVisible()
    await expect(gallery.locator('#main-die-3d')).toBeVisible()
    const counter = gallery.locator('.roll-gallery-count')
    await expect(counter).toHaveText(/^1 \/ \d+$/)

    // A visible wrapper/counter does not prove the absolutely positioned
    // covers are painted inside the overflow-clipped gallery (#6024).
    const viewport = gallery.locator('.roll-gallery')
    const active = gallery.locator('.roll-cover-center')
    const neighbor = gallery.locator('.roll-gallery-cover:not(.roll-cover-center):not(.roll-cover-far)').first()
    for (const width of [320, 390]) {
      await page.setViewportSize({ width, height: 844 })
      await expect.poll(async () => {
        const clip = await viewport.boundingBox()
        const cover = await active.boundingBox()
        const adjacent = await neighbor.boundingBox()
        if (!clip || !cover || !adjacent) return false
        const intersectionWidth = Math.min(clip.x + clip.width, adjacent.x + adjacent.width) - Math.max(clip.x, adjacent.x)
        const intersectionHeight = Math.min(clip.y + clip.height, adjacent.y + adjacent.height) - Math.max(clip.y, adjacent.y)
        return (
          clip.height >= cover.height &&
          cover.height > 0 &&
          cover.width > 0 &&
          cover.y >= clip.y &&
          cover.y + cover.height <= clip.y + clip.height &&
          Math.abs(cover.x + cover.width / 2 - (clip.x + clip.width / 2)) < 2 &&
          intersectionWidth > 0 &&
          intersectionWidth < adjacent.width &&
          intersectionHeight > 0
        )
      }).toBe(true)
      await expect(active.getByTestId('comic-issue-cover-placeholder')).toBeVisible()
      await active.click({ trial: true })
    }

    const next = gallery.getByRole('button', { name: 'Next comic' })
    const previous = gallery.getByRole('button', { name: 'Previous comic' })
    const total = Number((await counter.textContent())?.split('/')[1]?.trim() ?? '0')
    expect(total).toBeGreaterThan(1)

    await next.click()
    await expect(counter).toHaveText(`2 / ${total}`)
    await next.click()
    await expect(counter).toHaveText(`1 / ${total}`)
    await previous.click()
    await expect(counter).toHaveText(`${total} / ${total}`)
  })

  test('phone Roll keeps the active cover and controls above navigation through viewport changes (#6027)', async ({
    authenticatedPage,
  }, testInfo) => {
    const page = authenticatedPage
    await setupPopulatedPhoneRoll(page)
    for (const [width, height] of [[320, 480], [320, 568], [375, 667], [390, 844], [393, 852], [430, 932], [390, 844]]) {
      await page.setViewportSize({ width, height })
      // The same measurement runs in the CI-matched rendered UI audit so this
      // geometry is observed at the exact head on normal PR checks.
      await assertRollCockpitGeometry(page, { width, height })
      await testInfo.attach(`roll-${width}x${height}`, { body: await page.screenshot(), contentType: 'image/png' })
    }
  })

  test('phone Roll renders a full d6 pool with loaded cover art (#6027)', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await page.setViewportSize({ width: 390, height: 844 })
    await page.route('**/api/v2/issues/cards', async (route) => {
      const response = await route.fetch()
      const payload = await response.json() as { items?: Array<{ cover_image_url?: string | null }> }
      for (const card of payload.items ?? []) card.cover_image_url = COVER_DATA_URI
      await route.fulfill({ response, json: payload })
    })
    for (let index = 1; index <= 6; index += 1) {
      await createThread(page, {
        title: `Full Pool Comic ${index}`,
        format: 'Comic',
        issues_remaining: 2,
        total_issues: 2,
      })
    }
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    const gallery = page.getByTestId('roll-mobile-gallery')
    await expect(page.getByText('6 in play', { exact: true })).toBeVisible()
    await expect(page.locator('[data-smaller-than-die]')).toHaveCount(0)
    await expect(gallery.locator('[data-roll-face]')).toHaveCount(6)
    const activeImage = gallery.locator('.roll-cover-center img')
    await expect(activeImage).toBeVisible()
    await expect.poll(() => activeImage.evaluate((image) => {
      const artwork = image as HTMLImageElement
      return artwork.complete && artwork.naturalWidth === 400 && artwork.naturalHeight === 600
    })).toBe(true)
    await assertRollCockpitGeometry(page, { width: 390, height: 844 })
  })

  test('phone Roll respects safe-area clearance (#6027)', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await setupPopulatedPhoneRoll(page)
    const gallery = page.getByTestId('roll-mobile-gallery')
    const active = gallery.locator('.roll-cover-center')
    const identity = gallery.getByTestId('roll-gallery-title')
    const nav = page.getByRole('navigation', { name: 'Mobile navigation' })
    // Synthetic insets are injected by this test; shipped CSS keeps only env().
    const removeSafeArea = await installSyntheticSafeArea(page, { top: 24, bottom: 34 })
    try {
      await expect.poll(async () => {
        const [cover, bottom, title, scroll] = await Promise.all([
          active.boundingBox(), nav.boundingBox(), identity.boundingBox(), readAppScrollDimensions(page),
        ])
        return !!cover && !!bottom && !!title && bottom.height >= 90 && cover.y >= 24
          && title.y + title.height <= bottom.y
          && appScrollFitsViewport(scroll, { width: 390, height: 844 })
      }).toBe(true)
    } finally {
      await removeSafeArea()
    }
  })

  test('phone Roll exposes help, keyboard browsing, overflow dismissal and winner (#6027)', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await setupPopulatedPhoneRoll(page)
    const gallery = page.getByTestId('roll-mobile-gallery')
    const active = gallery.locator('.roll-cover-center')
    const overflow = page.getByLabel('More Roll actions')
    const die = page.locator('#main-die-3d')
    await expect(page.getByRole('heading', { name: 'Roll', exact: true })).toHaveCount(1)
    const help = page.getByText(/^5 of 6 faces in play$/)
    await help.click()
    await expect(page.locator('[data-smaller-than-die]')).toBeVisible()
    await help.click()
    await expect(page.locator('[data-smaller-than-die]')).not.toBeVisible()
    const first = await active.getAttribute('data-roll-thread-id')
    await gallery.getByRole('button', { name: 'Next comic' }).click()
    await expect(active).not.toHaveAttribute('data-roll-thread-id', first ?? '')
    await gallery.getByRole('button', { name: 'Previous comic' }).click()
    await expect(active).toHaveAttribute('data-roll-thread-id', first ?? '')
    const track = gallery.getByRole('group', { name: 'Comic gallery, use arrow keys to browse' })
    await track.focus()
    await expect(track).toBeFocused()
    await track.press('ArrowRight')
    await expect(active).not.toHaveAttribute('data-roll-thread-id', first ?? '')
    await track.press('ArrowLeft')
    await expect(active).toHaveAttribute('data-roll-thread-id', first ?? '')
    await expect(active.getByTestId('comic-issue-cover-placeholder')).toBeVisible()
    await overflow.click()
    const reset = page.getByRole('menuitem', { name: 'Reset Dice', exact: true })
    await expect(reset).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(reset).not.toBeVisible()
    await expect(overflow).toBeFocused()
    await overflow.click()
    await track.click({ position: { x: 5, y: 5 } })
    await expect(reset).not.toBeVisible()
    const announcement = page.getByTestId('roll-winner-announcement')
    await expect(announcement).toBeEmpty()
    const eligibleTitles = await gallery.locator('[data-roll-face]').evaluateAll((faces) =>
      faces.map((face) => face.getAttribute('aria-label') ?? ''))
    await die.click()
    // The committed roll is the state that gates the Rate transition: the
    // page-level announcement is populated only after rolling settles, so
    // waiting on it keeps the rating assertion deterministic at default timeout.
    await expect(announcement).toHaveText(/^Rolled .+/)
    await expect(page.locator('#rating-input')).toBeVisible()
    const announced = (await announcement.textContent() ?? '').replace(/^Rolled /, '').split(' #')[0]
    expect(eligibleTitles.some((label) => label.includes(announced))).toBe(true)
  })

  test('phone Roll preserves die, reset, shuffle and manual-pick actions (#6027)', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    await setupPopulatedPhoneRoll(page)
    const header = page.locator('header')
    const gallery = page.getByTestId('roll-mobile-gallery')

    await header.getByRole('button', { name: /^current die d6$/i }).click()
    const dieDialog = page.getByRole('dialog', { name: 'Select Die' })
    await expect(dieDialog).toBeVisible()
    await dieDialog.getByRole('button', { name: 'd4', exact: true }).click()
    await expect(dieDialog).toBeHidden()
    await expect(header.getByRole('button', { name: /^current die d4$/i })).toBeVisible()
    await expect(gallery.locator('[data-roll-face]')).toHaveCount(4)

    await header.getByLabel('More Roll actions').click()
    await page.getByRole('menuitem', { name: 'Reset Dice', exact: true }).click()
    await expect(dieDialog).toBeVisible()
    await page.getByTestId('reset-dice').click()
    await expect(dieDialog).toBeHidden()
    await expect(header.getByRole('button', { name: /^current die d6$/i })).toBeVisible()
    await expect(gallery.locator('[data-roll-face]')).toHaveCount(5)

    await header.getByRole('button', { name: 'Shuffle queue', exact: true }).click()
    const shuffleDialog = page.getByTestId('shuffle-queue-dialog')
    await expect(shuffleDialog).toBeVisible()
    await shuffleDialog.getByTestId('confirm-shuffle-queue').click()
    await expect(shuffleDialog).toBeHidden()
    await expect(gallery.locator('[data-roll-face]')).toHaveCount(5)

    await header.getByRole('button', { name: 'Pick manually', exact: true }).click()
    const picker = page.getByRole('dialog', { name: 'Pick manually' })
    await expect(picker).toBeVisible()
    await picker.getByRole('button', { name: 'Close modal' }).click()
    await expect(picker).toBeHidden()
  })

  test('Roll controls remain reachable at short, wide and enlarged viewports (#6027)', async ({ authenticatedPage }, testInfo) => {
    const page = authenticatedPage
    await setupPopulatedPhoneRoll(page)
    const gallery = page.getByTestId('roll-mobile-gallery')
    const pick = page.getByRole('button', { name: 'Pick manually' })
    for (const [width, height] of [[320, 480], [667, 375]]) {
      await page.setViewportSize({ width, height })
      await expect(gallery).toBeVisible()
      await pick.scrollIntoViewIfNeeded()
      await pick.click({ trial: true })
      await expect.poll(async () => {
        const scroll = await readAppScrollDimensions(page)
        return scroll.width <= width + 1
      }).toBe(true)
      await testInfo.attach(`roll-short-${width}x${height}`, { body: await page.screenshot(), contentType: 'image/png' })
    }
    for (const [width, height] of [[768, 1024], [1440, 900]]) {
      await page.setViewportSize({ width, height })
      await expect(gallery).toHaveCount(0)
      const board = page.locator('.roll-cover-board')
      await expect(board).toBeVisible()
      await expect(board.locator('#main-die-3d')).toBeVisible()
      await expect.poll(async () => {
        const scroll = await readAppScrollDimensions(page)
        return scroll.width <= width + 1
      }).toBe(true)
      await testInfo.attach(`roll-${width}x${height}`, { body: await page.screenshot(), contentType: 'image/png' })
    }
    await page.setViewportSize({ width: 390, height: 844 })
    await expect(gallery).toBeVisible()
    // Text enlargement may legitimately scroll; controls must remain reachable.
    await page.evaluate(() => { document.documentElement.style.fontSize = '200%' })
    await pick.scrollIntoViewIfNeeded()
    await pick.focus()
    await expect(pick).toBeFocused()
    await pick.click({ trial: true })
    await page.evaluate(() => { document.documentElement.style.fontSize = '' })
  })

  test('reduced motion skips the decorative cover flight but still reaches Rate', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.emulateMedia({ reducedMotion: 'reduce' })
    await createThread(page, {
      title: 'Reduced Motion Series',
      format: 'Comic',
      issues_remaining: 2,
      total_issues: 2,
    })
    await gotoRollPage(page)
    await waitForRollPageReady(page)

    await page.locator('#main-die-3d').click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    await expect(page.getByTestId('roll-cover-flight')).toHaveCount(0)
  })
})
