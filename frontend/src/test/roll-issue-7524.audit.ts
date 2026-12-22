import { expect, test } from './fixtures'
import type { Page } from '@playwright/test'
import { openRollPage } from './rollStageFixtures'

async function geometry(page: Page) {
  return page.getByTestId('roll-stage').evaluate((stage) => {
    const die = stage.querySelector('[data-testid="main-die-3d"]')
    if (!die) throw new Error('No die on the ready stage')
    const box = (el: Element) => {
      const { x, y, width, height } = el.getBoundingClientRect()
      // Compare document coordinates independently of disclosure focus/scroll.
      return [x + window.scrollX, y + window.scrollY, width, height]
    }
    return { stage: box(stage), die: box(die) }
  })
}

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`first snooze and its disclosure leave the ready stage in place at ${viewport.width}px`, async ({ page }) => {
    await page.route('**/api/v2/roll/offer', async (route) => {
      await new Promise((resolve) => setTimeout(resolve, 2000))
      await route.fallback()
    })
    await openRollPage(page, viewport)
    const die = page.getByTestId('main-die-3d')
    const disclosure = page.getByRole('button', { name: 'Snoozed (1)' })
    await expect(die).toBeEnabled()
    await expect(page.getByTestId('roll-status-line')).toContainText('comics in the pool')
    await expect(disclosure).toHaveCount(0)
    await page.evaluate(() => document.fonts.ready.then(() => undefined))
    const empty = await geometry(page)
    expect(empty.die[2]).toBeGreaterThan(0)
    expect(empty.stage[3]).toBeGreaterThan(0)

    // Seed the same persisted snooze state the app reads on a subsequent visit,
    // without introducing a simultaneous die-size or result-state transition.
    await page.context().addCookies([{
      name: 'comicpile_roll_snoozes', value: encodeURIComponent('[11]'), url: page.url(),
    }])
    await page.reload({ waitUntil: 'domcontentloaded' })
    await expect(disclosure).toBeVisible()
    await expect(page.getByTestId('roll-status-line')).toContainText('comics in the pool')
    await expect.poll(() => geometry(page)).toEqual(empty)
    await disclosure.click()
    await expect(disclosure).toHaveAttribute('aria-expanded', 'true')
    await expect(page.getByRole('button', { name: 'Unsnooze this comic' })).toBeVisible()
    expect(await geometry(page)).toEqual(empty)
    await disclosure.click()
    await expect(disclosure).toHaveAttribute('aria-expanded', 'false')
    expect(await geometry(page)).toEqual(empty)

    // The disclosure did not obscure the actual die: complete a delayed offer.
    // Time tap-to-settled inside the page so a busy runner cannot skew it.
    await page.evaluate(() => {
      document.addEventListener('pointerdown', () => performance.mark('roll-tap'), { capture: true, once: true })
      const observer = new MutationObserver(() => {
        if (!document.querySelector('[data-roll-settled-issue-id="10"]')) return
        performance.mark('roll-settled')
        observer.disconnect()
      })
      observer.observe(document.body, { subtree: true, childList: true, attributes: true })
    })
    await die.click()
    await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-issue-id', '10', { timeout: 20_000 })
    const elapsed = await page.evaluate(() => performance.measure('roll', 'roll-tap', 'roll-settled').duration)
    // The result cannot settle before the injected 2s offer delay has passed.
    expect(elapsed).toBeGreaterThanOrEqual(1900)
  })
}
