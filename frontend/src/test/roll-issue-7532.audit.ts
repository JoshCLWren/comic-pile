import { expect } from '@playwright/test'
import { test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { openRollPage } from './rollStageFixtures'

// The test holds the offer and moves the fake page clock this far, so a slow
// runner cannot change the measured time.
const OFFER_DELAY_MS = 2000

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  const phone = viewport.width === 390

  test.describe(`Ready die at ${viewport.width}px`, () => {
    test.use({ hasTouch: phone, reducedMotion: phone ? 'reduce' : 'no-preference' })

    test('is the sole Roll action and stays readable before a slow offer', async ({ page }) => {
      await page.clock.install()
      await openRollPage(page, viewport, { value: 20 })
      const offers = await gateRollOffers(page)

      // Catch a second visible Roll CTA even if it has no primary-action marker.
      await expect(page.getByRole('button', {
        name: /^(?:begin|roll(?: the (?:dice|die|d\d+)| d\d+| again)?|flip the coin)$/i,
      })).toHaveCount(1)

      const die = page.getByRole('button', { name: 'Roll the d20', exact: true })
      const hint = page.getByText('Tap the die to roll', { exact: true })
      await expect(die).toBeVisible()
      await expect(page.locator('[data-roll-primary-action="roll"]')).toHaveCount(1)
      await expect(hint).toBeInViewport({ ratio: 1 })
      await expect(die).toBeInViewport({ ratio: 1 })
      expect(await hint.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true)
      expect(await hint.evaluate(el => parseFloat(getComputedStyle(el).fontSize))).toBeGreaterThanOrEqual(16)
      const bounds = await die.boundingBox()
      expect(bounds?.width).toBeGreaterThanOrEqual(44)
      expect(bounds?.height).toBeGreaterThanOrEqual(44)

      await page.getByTestId('roll-candidates-trigger').click()
      await expect(page.getByRole('dialog', { name: 'Roll candidates' })).toBeVisible()
      await page.keyboard.press('Escape')
      await expect(page.getByRole('dialog', { name: 'Roll candidates' })).toBeHidden()
      expect(offers.posts()).toBe(0)

      // Capture the activation and rendered result on the page's own clock,
      // not the test runner's clock (which includes Playwright/CI scheduling).
      // The button's keydown handler consumes Enter/Space and prevents the
      // native click, so start on either activation path: tap/click at 390px,
      // Tab+Enter at 1440px.
      await die.evaluate(button => {
        let started: number | null = null
        const start = (at: number) => {
          if (started !== null) return
          started = at
          const observer = new MutationObserver(() => {
            const rating = document.querySelector('[data-testid="read-offer"]')
            if (!rating || rating.getBoundingClientRect().height === 0) return
            document.documentElement.setAttribute('data-activation-to-offer-ms', String(performance.now() - at))
            observer.disconnect()
          })
          observer.observe(document.body, { childList: true, subtree: true, attributes: true })
        }
        button.addEventListener('click', () => start(performance.now()), { capture: true, once: true })
        button.addEventListener('keydown', (event) => {
          // SAFETY: this listener is registered for `keydown` only, and the DOM
          // dispatches keydown as a KeyboardEvent (GlobalEventHandlersEventMap:
          // "keydown": KeyboardEvent), so the cast preserves the real runtime
          // type and `.key` is defined.
          const key = (event as KeyboardEvent).key
          if (key === 'Enter' || key === ' ') start(performance.now())
        }, { capture: true })
      })

      try {
        if (phone) {
          await die.tap()
        } else {
          // Tab through the page's real focus order; other chrome may precede the die.
          for (let step = 0; step < 30 && !(await die.evaluate(el => el === document.activeElement)); step += 1) {
            await page.keyboard.press('Tab')
          }
          await expect(die).toBeFocused()
          await expect(die).toHaveCSS('outline-style', 'solid')
          await expect(die).toHaveCSS('outline-width', '2px')
          await page.keyboard.press('Enter')
        }

        await offers[0].requested
        await page.clock.runFor(OFFER_DELAY_MS)
        await expect(hint).toBeHidden()
        await expect(die).toHaveAttribute('aria-busy', 'true')
        await expect(die).toBeDisabled()
        await expect(page.getByTestId('read-offer')).toHaveCount(0)
      } finally {
        offers[0].release()
      }
      await expect(page.getByTestId('read-offer')).toBeVisible({ timeout: 15000 })
      await expect.poll(() => page.evaluate(() =>
        document.documentElement.getAttribute('data-activation-to-offer-ms'),
      )).not.toBeNull()
      const elapsed = await page.evaluate(() => Number(
        document.documentElement.getAttribute('data-activation-to-offer-ms'),
      ))
      expect(elapsed, 'page-measured activation-to-offer includes the injected 2s offer delay')
        .toBeGreaterThanOrEqual(OFFER_DELAY_MS)
      test.info().annotations.push({ type: 'activation-to-offer-ms', description: String(elapsed) })
      expect(offers.posts()).toBe(1)
    })
  })
}
