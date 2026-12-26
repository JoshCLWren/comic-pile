/**
 * #7501 browser audit: the eligible-ids answer carries `pool_version` and a
 * version-derived validator, and the Roll page still shows and rolls the same
 * faces.
 *
 * The server now answers a matching `If-None-Match` with 304 from the pool
 * version, without the eligibility query. Playwright routing turns off the
 * browser HTTP cache, so this audit cannot replay a real 304. It proves the
 * screen side instead: the new body field and validator headers are accepted,
 * the cards the page asks for are exactly the eligible issue ids, the Roll
 * controls stay usable, and a 2 s offer still reaches the rating on the
 * page's own clock. The test holds the offer and moves the fake page clock
 * 2 s, so a slow runner cannot change the measured time.
 */
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { openRollPage } from './rollStageFixtures'

const OFFER_DELAY_MS = 2000
const DIE = 6
const POOL_VERSION = 41

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  const phone = viewport.width === 390

  test.describe(`Roll pool version at ${viewport.width}px`, () => {
    test.use({ hasTouch: phone, reducedMotion: phone ? 'reduce' : 'no-preference' })

    test('keeps the eligible faces and rolls through a slow offer', async ({ page }) => {
      await page.clock.install()
      const served: number[] = Array.from({ length: DIE }, (_, index) => (index + 1) * 10)
      let eligibleReads = 0
      await page.route('**/api/v2/roll/eligible-issue-ids**', async route => {
        eligibleReads += 1
        await route.fulfill({
          json: {
            die: DIE,
            thread_ids: served.map(issueId => issueId / 10),
            issue_ids: served,
            pool_reason: 'ready',
            pool_version: POOL_VERSION,
          },
          headers: {
            ETag: `W/"pool-${POOL_VERSION}"`,
            'Cache-Control': 'private, no-cache',
            Vary: 'Authorization, Cookie',
          },
        })
      })
      const requestedCards: number[] = []
      page.on('request', request => {
        if (request.method() !== 'POST') return
        if (!new URL(request.url()).pathname.endsWith('/issues/cards')) return
        // SAFETY: the Roll card batch body is a plain object with an
        // `issue_ids` array by contract (see rollStageFixtures.ts).
        const body = request.postDataJSON() as { issue_ids?: number[] }
        requestedCards.push(...(body.issue_ids ?? []))
      })

      await openRollPage(page, viewport, { value: DIE })
      expect(eligibleReads).toBeGreaterThanOrEqual(1)
      await expect(page.getByTestId('roll-candidates-trigger')).toContainText(`Candidates (${DIE})`)

      await page.getByTestId('roll-candidates-trigger').click()
      const dialog = page.getByRole('dialog', { name: 'Roll candidates' })
      await expect(dialog).toBeVisible()
      await page.keyboard.press('Escape')
      await expect(dialog).toBeHidden()

      // Every card the page asked for is one of the served eligible issue ids.
      for (const issueId of requestedCards) expect(served).toContain(issueId)

      const offers = await gateRollOffers(page)

      const die = page.getByRole('button', { name: `Roll the d${DIE}`, exact: true })
      await expect(die).toBeVisible()
      await expect(die).toBeEnabled()
      await expect(die).toBeInViewport({ ratio: 1 })
      const bounds = await die.boundingBox()
      expect(bounds?.width).toBeGreaterThanOrEqual(44)
      expect(bounds?.height).toBeGreaterThanOrEqual(44)

      // Measure activation to rating on the page's own clock.
      await die.evaluate(button => {
        const start = (at: number) => {
          const observer = new MutationObserver(() => {
            const rating = document.querySelector('[data-testid="read-offer"]')
            if (!rating || rating.getBoundingClientRect().height === 0) return
            document.documentElement.setAttribute('data-activation-to-offer-ms', String(performance.now() - at))
            observer.disconnect()
          })
          observer.observe(document.body, { childList: true, subtree: true, attributes: true })
        }
        button.addEventListener('click', () => start(performance.now()), { capture: true, once: true })
      })

      try {
        if (phone) await die.tap()
        else await die.click()
        await offers[0].requested
        // Jump the page clock instead of stepping every Three.js frame for 2 s:
        // a busy software renderer can turn runFor into a real-time wait long
        // enough for the offer client to time out and replay the POST.
        await page.clock.fastForward(OFFER_DELAY_MS)
        await expect(die).toHaveAttribute('aria-busy', 'true')
        await expect(page.getByTestId('read-offer')).toHaveCount(0)
      } finally {
        offers[0].release()
      }
      await expect(page.getByTestId('read-offer')).toBeVisible({ timeout: OFFER_DELAY_MS + 15_000 })
      await expect.poll(() => page.evaluate(() =>
        document.documentElement.getAttribute('data-activation-to-offer-ms'),
      )).not.toBeNull()
      const elapsed = await page.evaluate(() => Number(
        document.documentElement.getAttribute('data-activation-to-offer-ms'),
      ))
      expect(elapsed, 'page-measured activation-to-offer includes the injected 2s offer delay')
        .toBeGreaterThanOrEqual(OFFER_DELAY_MS)
      test.info().annotations.push({ type: 'activation-to-offer-ms', description: String(elapsed) })
      test.info().annotations.push({ type: 'eligible-reads', description: String(eligibleReads) })
      expect(offers.posts()).toBe(1)
      for (const issueId of requestedCards) expect(served).toContain(issueId)
    })
  })
}
