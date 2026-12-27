/**
 * #8103 browser audit: the Roll page's pop-up message must stay clear of the
 * fixed bottom navigation and the main Read it action on phones.
 *
 * On a phone, a Roll offer that snoozes a passed series shows the
 * "snoozed until tomorrow" toast while the result's Read it button is on
 * screen. The toast used to sit at the bottom right, over the bottom menu and
 * partly over Read it (#8103). This audit drives that real offer path at 390 px
 * and measures the toast, mobile navigation and Read it rectangles.
 */
import { expect, test, type Locator } from '@playwright/test'
import { gateRollOffers } from './gatedRollOffers'
import { openRollPage } from './rollStageFixtures'

const OFFER_DELAY_MS = 2000
const DIE = 6
const PHONE_MAX_WIDTH = 767

interface Rect {
  x: number
  y: number
  width: number
  height: number
}

function viewportRect(target: Locator): Promise<Rect> {
  return target.evaluate((element) => {
    const { x, y, width, height } = element.getBoundingClientRect()
    return { x, y, width, height }
  })
}

function overlaps(a: Rect, b: Rect): boolean {
  return a.x < b.x + b.width
    && a.x + a.width > b.x
    && a.y < b.y + b.height
    && a.y + a.height > b.y
}

test('#8103 Roll pop-up message clears the bottom menu and Read it', async ({ page }) => {
  const viewport = page.viewportSize()
  if (!viewport) throw new Error('Audit requires a viewport')

  await page.clock.install()
  await openRollPage(page, viewport, { value: DIE }, {
    offers: [{
      threadId: 1,
      issueId: 10,
      title: 'Stage Comic 1',
      issueNumber: '1',
      result: 1,
      snoozedThreadId: 2,
      snoozedCount: 1,
    }],
  })
  const offers = await gateRollOffers(page)
  const die = page.getByTestId('main-die-3d')
  await expect(die).toBeEnabled({ timeout: 15_000 })
  try {
    await die.click()
    await offers[0].requested
    await page.clock.fastForward(OFFER_DELAY_MS)
  } finally {
    offers[0].release()
  }

  const readIt = page.getByTestId('read-offer')
  await expect(readIt).toBeVisible({ timeout: OFFER_DELAY_MS + 15_000 })
  const toast = page.getByTestId('toast-notification')
  await expect(toast).toContainText('snoozed until tomorrow.')
  await expect(toast).toBeVisible()

  if (viewport.width > PHONE_MAX_WIDTH) return

  const mobileNav = page.getByRole('navigation', { name: 'Mobile navigation' })
  await expect(mobileNav).toBeVisible()
  const toastRect = await viewportRect(toast)
  const navRect = await viewportRect(mobileNav)
  const readItRect = await viewportRect(readIt)
  expect(overlaps(toastRect, navRect), 'message overlaps the bottom menu').toBe(false)
  expect(overlaps(toastRect, readItRect), 'message overlaps Read it').toBe(false)
})
