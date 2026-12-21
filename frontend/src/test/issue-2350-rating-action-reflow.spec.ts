/**
 * Narrow rating action coverage (#2350, refreshed for DecisionCard in #3001).
 * Measure the current action container and touch targets at tablet and phone
 * widths so desktop clustering changes cannot break narrow containment.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { createThread, gotoRollPage } from './helpers'

const TABLET_VIEWPORT = { width: 800, height: 1094 }
const MOBILE_VIEWPORT = { width: 390, height: 844 }

type Box = {
  left: number
  right: number
  top: number
  bottom: number
  width: number
  height: number
} | null

interface ReflowGeometry {
  viewport: { width: number; height: number }
  scrollWidth: number
  grid: Box
  actionsCell: Box
  secondary: Box
  comic: Box
  decision: Box
  secondaryButtons: Array<{
    left: number
    right: number
    top: number
    bottom: number
    width: number
    height: number
    text: string
  }>
}

function noIdentity() {
  return {
    issue_id: 1,
    thread_id: 1,
    thread_title: 'Reflow Thread',
    has_confirmed_identity: false,
    confirmed_mappings: [],
    candidate_mappings: [],
    has_unresolved: false,
  }
}

async function installRatingRoutes(page: Page): Promise<void> {
  await page.route('**/v2/threads/*/readingOrders', (route) =>
    route.fulfill({ json: { reading_orders: [] } }),
  )
  await page.route('**/v2/threads/*/connections', (route) =>
    route.fulfill({ json: { connected_threads: [] } }),
  )
  await page.route('**/v2/threads/*/reading-order-group-memberships', (route) =>
    route.fulfill({ json: [] }),
  )
  await page.route('**/v2/issues/*/reader-context', (route) =>
    route.fulfill({ json: null }),
  )
  await page.route('**/v1/issues/*/comicvine', (route) =>
    route.fulfill({ json: null }),
  )
  await page.route('**/v2/comicvine/issues/*/identity', (route) =>
    route.fulfill({ json: noIdentity() }),
  )
}

async function enterRatingView(page: Page): Promise<void> {
  await installRatingRoutes(page)
  await gotoRollPage(page)
  // #6045: the die fills the stage and the roll opens the rating view directly;
  // the retired inline face board is no longer an intermediate step.
  await page.locator('#main-die-3d').click()
  await expect(page.getByTestId('rating-pillars-grid')).toBeVisible({ timeout: 20000 })
  await expect(page.getByTestId('rating-actions')).toBeVisible()
  await page.evaluate(async () => {
    if (document.fonts) {
      await document.fonts.ready
    }
  })
  await page.waitForTimeout(150)
}

async function readReflowGeometry(page: Page): Promise<ReflowGeometry> {
  return page.evaluate(() => {
    const rect = (element: Element | null): Box => {
      if (!element) return null
      const r = element.getBoundingClientRect()
      return {
        left: r.left,
        right: r.right,
        top: r.top,
        bottom: r.bottom,
        width: r.width,
        height: r.height,
      }
    }
    const secondary = document.querySelector('[data-testid="rating-secondary-actions"]')
    const buttons = secondary ? Array.from(secondary.querySelectorAll('button')) : []
    return {
      viewport: { width: window.innerWidth, height: window.innerHeight },
      scrollWidth: document.documentElement.scrollWidth,
      grid: rect(document.querySelector('[data-testid="rating-pillars-grid"]')),
      actionsCell: rect(document.querySelector('[data-testid="rating-actions"]')),
      secondary: rect(secondary),
      comic: rect(document.querySelector('[data-testid="rating-region-comic"]')),
      decision: rect(document.querySelector('[data-testid="rating-region-decision"]')),
      secondaryButtons: buttons.map((button) => {
        const r = button.getBoundingClientRect()
        return {
          left: r.left,
          right: r.right,
          top: r.top,
          bottom: r.bottom,
          width: r.width,
          height: r.height,
          text: (button.textContent ?? '').trim(),
        }
      }),
    }
  })
}

function distinctRows(buttons: ReflowGeometry['secondaryButtons']): number {
  const tops = buttons.map((button) => Math.round(button.top))
  return new Set(tops).size
}

/** The two peer actions stay full-weight; Manage is a quiet menu trigger (#7543). */
function peerButtons(g: ReflowGeometry): ReflowGeometry['secondaryButtons'] {
  return g.secondaryButtons.filter((button) => !button.text.startsWith('Manage'))
}

function manageButton(g: ReflowGeometry): ReflowGeometry['secondaryButtons'][number] | undefined {
  return g.secondaryButtons.find((button) => button.text.startsWith('Manage'))
}

function assertNoHorizontalOverflow(g: ReflowGeometry): void {
  expect(g.scrollWidth).toBeLessThanOrEqual(g.viewport.width + 1)
}

test.describe('rating action cluster reflow (issue #2350)', () => {
  test('tablet 800×1094: cluster spans available grid width and secondaries are not cramped', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize(TABLET_VIEWPORT)
    await createThread(page, {
      title: 'Reflow Tablet Thread',
      issues_remaining: 3,
      total_issues: 3,
    })
    await enterRatingView(page)

    await expect(page.getByTestId('phone-rating-stars')).toBeHidden()
    await expect(page.getByRole('slider', { name: /rating from/i })).toHaveCSS('opacity', '1')

    const g = await readReflowGeometry(page)
    expect(g.grid).not.toBeNull()
    expect(g.actionsCell).not.toBeNull()
    expect(g.secondary).not.toBeNull()

    // The cluster must use the available content width, not leave a
    // phone-width column beside empty space (acceptance criterion #1/#6).
    expect(g.actionsCell!.width / g.grid!.width).toBeGreaterThan(0.85)

    // Two peer actions (Roll again / Cancel roll) plus the quiet Manage menu
    // trigger that now owns the rare actions (#7543).
    expect(g.secondaryButtons).toHaveLength(3)
    const peers = peerButtons(g)
    expect(peers).toHaveLength(2)
    // At tablet the peer secondaries lay out on one spread row, each with a
    // comfortable tap width instead of a phone-sized squeezed lane.
    const rows = distinctRows(peers)
    expect(rows).toBe(1)
    for (const button of peers) {
      expect(button.width).toBeGreaterThanOrEqual(120)
      expect(button.height).toBeGreaterThanOrEqual(44)
    }
    // The menu trigger stays a real tap target without claiming peer width.
    expect(manageButton(g)!.height).toBeGreaterThanOrEqual(44)

    assertNoHorizontalOverflow(g)
  })

  test('phone 390×844: decision stacks below comic and actions stay contained and tappable', async ({
    authenticatedPage,
  }) => {
    const page = authenticatedPage
    await page.setViewportSize(MOBILE_VIEWPORT)
    await createThread(page, {
      title: 'Reflow Mobile Thread',
      issues_remaining: 3,
      total_issues: 3,
    })
    await enterRatingView(page)

    const g = await readReflowGeometry(page)
    expect(g.grid).not.toBeNull()
    expect(g.actionsCell).not.toBeNull()
    expect(g.secondary).not.toBeNull()

    expect(g.secondaryButtons).toHaveLength(3)
    expect(g.comic).not.toBeNull()
    expect(g.decision).not.toBeNull()
    expect(g.decision!.top).toBeGreaterThanOrEqual(g.comic!.bottom)
    expect(g.actionsCell!.width / g.grid!.width).toBeGreaterThan(0.85)
    for (const button of g.secondaryButtons) {
      expect(button.height).toBeGreaterThanOrEqual(44)
      expect(button.left).toBeGreaterThanOrEqual(g.actionsCell!.left)
      expect(button.right).toBeLessThanOrEqual(g.actionsCell!.right + 1)
    }
    for (const button of peerButtons(g)) {
      expect(button.width).toBeGreaterThanOrEqual(96)
    }

    const stars = page.getByTestId('phone-rating-stars')
    const rating = page.getByRole('slider', { name: /rating from/i })
    await expect(stars.locator(':scope > span')).toHaveCount(5)
    await expect(stars).toBeVisible()
    await expect(rating).toHaveAttribute('step', '0.5')
    await expect(rating).toHaveCSS('opacity', '0')
    const pendingRatings: number[] = []
    await page.route('**/v2/issues/*', async (route) => {
      if (route.request().method() !== 'PATCH') return route.fallback()
      pendingRatings.push(route.request().postDataJSON().rating)
      // Record the production transport without altering the test database.
      await route.fulfill({ status: 409, json: { detail: 'Test intercepted the rating save' } })
    })
    const box = (await stars.boundingBox())!
    await stars.click({ position: { x: box.width * 0.65, y: box.height / 2 } })
    await expect(rating).toHaveValue('3.5')
    await expect(page.locator('#rating-value')).toHaveText('3.5')
    await expect(rating).toBeFocused()
    await rating.press('ArrowLeft')
    await expect(rating).toHaveValue('3')
    await rating.press('ArrowLeft')
    await expect(page.locator('#rating-value')).toHaveText('2.5')
    expect(pendingRatings).toEqual([])
    await page.getByTestId('save-and-continue').click()
    await expect.poll(() => pendingRatings).toEqual([2.5])

    assertNoHorizontalOverflow(g)
  })
})