/**
 * #7543 browser audit: the Roll result's actions explain themselves and the
 * rare ones stay behind one Manage menu.
 *
 * The real app opens on deterministic fixtures (rollStageFixtures). The one
 * roll holds `POST /api/v2/roll/offer` for 2 s, then answers from the
 * fixtures; the wait is measured with `performance.now()` inside the page.
 *
 * On the result screen at 390 px and 1440 px this audit checks what the
 * browser can see, with the strings as rendered at this head:
 * - primary: `Mark read & save` alone at the top of the action region;
 * - secondary group: `Snooze & roll again`, `Cancel roll`, `Manage`;
 * - rare actions only in the Manage menu: `Stop reading this series`
 *   ("Drops its unread issues from your reading order. Reading history and
 *   ratings stay.") and `Pick manually` ("Choose a specific series to read
 *   directly.");
 * - the menu opens from the keyboard, moves with arrows, and restores focus
 *   to its trigger on Escape;
 * - one back action per width, renamed `Go to My Comics`: the Rate-stage copy on
 *   phones (`md:hidden`) and the header copy at desktop, titled "Opens your
 *   queue. You can come back to this comic." where a title is exposed.
 *
 * State boundary: this spec asserts visibility, grouping and keyboard access
 * on the real screen. The mutations stay unit-covered by
 * `DecisionCard.test.tsx`: `stopReadingSeries({ thread_id: 1 })`, exactly one
 * `onOpenOverride` call, and the back action's `onBackToQueue`.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { gateRollOffers } from './gatedRollOffers'

const OFFER_DELAY_MS = 2000

const VIEWPORTS = [
  { name: 'phone-390x844', width: 390, height: 844 },
  { name: 'desktop-1440x900', width: 1440, height: 900 },
] as const

/**
 * Roll once and return how long the result took, measured inside the page.
 * The die button renders before its lazy renderer mounts, so wait for the
 * renderer surface and the loaded candidate count before pressing (#6853).
 */
async function rollOnce(page: Page, offer: Awaited<ReturnType<typeof gateRollOffers>>[number]): Promise<number> {
  await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Comics in this roll (6)')
  const startedAt = await page.evaluate(() => performance.now())
  try {
    await page.getByTestId('main-die-3d').click()
    await offer.requested
    // The fixture cannot answer until the test has observed the pending state.
    await expect(page.getByTestId('main-die-3d')).toHaveAttribute('aria-busy', 'true')
    await page.clock.fastForward(OFFER_DELAY_MS)
  } finally {
    offer.release()
    // Resume so post-response timers/RAF fire when the real fallback response arrives.
    await page.clock.resume()
  }
  await page.getByRole('button', { name: 'Read it' }).click()
  await expect(page.getByTestId('rating-pillars-grid')).toBeVisible({ timeout: 30_000 })
  return page.evaluate((start) => performance.now() - start, startedAt)
}

async function focusedItemText(page: Page): Promise<string> {
  return page.evaluate(() => document.activeElement?.textContent ?? '')
}

for (const viewport of VIEWPORTS) {
  test(`#7543 result actions stay explained and grouped at ${viewport.name}`, async ({ page }) => {
    await page.clock.install()
    await openRollPage(page, viewport)
    const [offer] = await gateRollOffers(page)
    const offers: string[] = []
    page.on('request', request => {
      if (request.method() === 'POST' && new URL(request.url()).pathname === '/api/v2/roll/offer') {
        offers.push(request.url())
      }
    })
    const elapsedMs = await rollOnce(page, offer)
    expect(offers).toHaveLength(1)
    // The injected 2 s really elapsed: measured in-page, not on the runner.
    expect(elapsedMs).toBeGreaterThanOrEqual(OFFER_DELAY_MS)

    // One back action per width, renamed to say where it goes.
    const headerBack = page.getByTestId('roll-back-to-queue')
    const stageBack = page.getByTestId('roll-rate-back-to-queue')
    if (viewport.width < 768) {
      await expect(stageBack).toBeVisible()
      await expect(headerBack).toBeHidden()
      await expect(stageBack).toContainText('Go to My Comics')
    } else {
      await expect(headerBack).toBeVisible()
      await expect(stageBack).toBeHidden()
      await expect(headerBack).toContainText('Go to My Comics')
      await expect(headerBack).toHaveAttribute(
        'title',
        'Opens My Comics. You can come back to this comic.',
      )
    }

    // The primary row stays one action; the secondary group sits below it.
    const actions = page.getByTestId('rating-actions')
    const primary = actions.getByTestId('save-and-continue')
    const secondary = actions.getByTestId('rating-secondary-actions')
    await expect(primary).toBeVisible()
    await expect(primary).toHaveText('Mark read & save')
    await expect(secondary).toBeVisible()
    await expect(secondary.getByTestId('reroll-offer')).toHaveText('Snooze & roll again')
    await expect(secondary.getByTestId('cancel-roll')).toHaveText('Cancel roll')
    await expect(secondary.getByRole('button')).toHaveCount(3)

    // Rare, consequential actions are not loose buttons on the row.
    await expect(page.getByRole('button', { name: 'Stop reading this series' })).toHaveCount(0)
    await expect(page.getByRole('button', { name: 'Pick manually' })).toHaveCount(0)

    const primaryBox = await primary.boundingBox()
    const secondaryBox = await secondary.boundingBox()
    if (!primaryBox || !secondaryBox) throw new Error('result action rows must be measurable')
    expect(primaryBox.y + primaryBox.height).toBeLessThanOrEqual(secondaryBox.y + 1)

    // Manage is a keyboard menu: Enter opens and focuses the first item,
    // arrows move, Escape closes and returns focus to the trigger.
    const trigger = secondary.getByTestId('roll-manage-menu')
    await trigger.scrollIntoViewIfNeeded()
    await trigger.focus()
    await page.keyboard.press('Enter')
    const menu = page.getByRole('menu', { name: 'Manage' })
    await expect(menu).toBeVisible()
    await expect(trigger).toHaveAttribute('aria-expanded', 'true')
    await expect(menu.getByRole('menuitem')).toHaveCount(2)
    const stopItem = menu.getByRole('menuitem', { name: 'Stop reading this series' })
    const pickItem = menu.getByRole('menuitem', { name: 'Pick manually' })
    await expect(stopItem).toBeVisible()
    await expect(stopItem).toContainText(
      'Drops its unread issues from your reading order. Reading history and ratings stay.',
    )
    await expect(pickItem).toBeVisible()
    await expect(pickItem).toContainText('Choose a specific series to read directly.')

    await expect.poll(() => focusedItemText(page)).toContain('Stop reading this series')
    await page.keyboard.press('ArrowDown')
    await expect.poll(() => focusedItemText(page)).toContain('Pick manually')
    await page.keyboard.press('Escape')
    await expect(menu).toBeHidden()
    await expect(trigger).toHaveAttribute('aria-expanded', 'false')
    await expect
      .poll(() => page.evaluate(() => document.activeElement?.getAttribute('data-testid') ?? ''))
      .toBe('roll-manage-menu')
  })
}
