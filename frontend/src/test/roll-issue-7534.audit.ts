import { expect } from '@playwright/test'
import { test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'
import { slowBaselineMs, warnWhenSlow } from './warnWhenSlow'

/** The test holds the offer and moves the fake page clock this far. */
const OFFER_DELAY_MS = 2000
/** Above this the tap acknowledgement emits a slow warning. It never fails. */
const ACK_SLOW_MS = slowBaselineMs('die acknowledges the tap') ?? 1000

declare global {
  interface Window {
    __rollT0?: number
    __rollT1?: number
    __rollT2?: number
  }
}

const issues = Array.from({ length: 6 }, (_, index) => ({
  issue_id: index + 1,
  issue_number: String(index + 1),
  thread_id: 1,
  thread_title: 'Mosaic panel',
  effective_rating: 4,
  cover_url: `https://covers.example.test/art/${index}.svg`,
}))

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`cover wall recedes behind the tappable die at ${viewport.width}px`, async ({ page }, info) => {
    await page.clock.install()
    await page.route('https://covers.example.test/art/**', async (route) => {
      const panel = Number(new URL(route.request().url()).pathname.split('/').pop()?.split('.')[0])
      await route.fulfill({
        contentType: 'image/svg+xml',
        body: `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 96"><rect width="64" height="96" fill="hsl(${panel * 55} 60% 45%)"/><path d="M0 82L64 6M0 90L64 14" stroke="white" stroke-width="3"/><text x="5" y="28" fill="white">${panel + 1}</text></svg>`,
      })
    })
    await openRollPage(page, viewport, { value: 20 }, {
      coverUrl: FIXTURE_COVER_URL,
      showcase: {
        scenes: [{
          canonical_creator_key: 'creator:focus', display_name: 'Fixture artist',
          average_rating: 4, ratings_count: 6, credited_roles: ['artist'],
          coverage: { status: 'complete', rated_issue_count: 6, unrated_attributed_issue_count: 0 },
          issues,
        }],
        fallback: { issues: [] }, seed: 1, next_page_token: null,
      },
    })
    const canvas = page.getByTestId('ambient-cover-canvas')
    await expect(canvas).toHaveAttribute('data-art-ready', 'true')
    const scrim = canvas.getByTestId('ambient-cover-scrim')
    // One even wash quiets the whole wall behind the die (#8014).
    await expect(scrim).toHaveCSS('background-color', /\/ 0\.75\)$/)
    await expect(scrim).toHaveCSS('mask-image', 'none')
    await expect(scrim).toHaveCSS('pointer-events', 'none')
    const offers = await gateRollOffers(page)
    const die = page.locator('#main-die-3d')
    await expect(die).toHaveCSS('backdrop-filter', 'none')
    await expect(die).toHaveCSS('mask-image', 'none')
    // Record the tap start from the dispatched gesture inside the page and
    // measure how quickly the die acknowledges it (starts rolling),
    // independently of the ~2s network. Starting the clock before the click
    // would also count Playwright's actionability wait: the audit shares the
    // runner with the parallel P0 workers, so two stable animation frames can
    // take a second under load even though the die never moves. That is
    // harness time, not the die's response, so the budget starts at the tap.
    await page.evaluate(() => {
      window.__rollT0 = undefined
      window.__rollT1 = undefined
      const die = document.getElementById('main-die-3d')!
      die.addEventListener('click', () => {
        if (window.__rollT0 === undefined) window.__rollT0 = performance.now()
      }, { capture: true, once: true })
      const obs = new MutationObserver(() => {
        if (window.__rollT1 === undefined && die.getAttribute('aria-busy') === 'true') {
          window.__rollT1 = performance.now()
          obs.disconnect()
        }
      })
      obs.observe(die, { attributes: true, attributeFilter: ['aria-busy'] })
    })
    const answered = page.waitForResponse((response) =>
      new URL(response.url()).pathname === '/api/v2/roll/offer' &&
      response.request().method() === 'POST' && response.ok(),
    )
    try {
      await die.click()
      await offers[0].requested
      // The page records the tap and its acknowledgement while the test still
      // holds the offer, so the die does not wait for the network.
      await page.waitForFunction(() => window.__rollT0 !== undefined && window.__rollT1 !== undefined)
      await page.clock.fastForward(OFFER_DELAY_MS)
    } finally {
      offers[0].release()
      // Resume so post-response timers/RAF fire when the real fallback response arrives.
      await page.clock.resume()
    }
    await answered
    await page.evaluate(() => { window.__rollT2 = performance.now() })
    // Verify the eventual winner.
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1', { timeout: 15000 })
    const timings = await page.evaluate(() => ({
      interactionMs: window.__rollT1! - window.__rollT0!,
      networkMs: window.__rollT2! - window.__rollT1!,
    }))
    // The acknowledgement came before the held offer (checked above). Its
    // time is a slow warning, not a failure (#7759). The offer keeps the
    // 2 s latency on the page clock.
    expect(timings.interactionMs).toBeGreaterThanOrEqual(0)
    warnWhenSlow('die acknowledges the tap', timings.interactionMs, {
      slowMs: ACK_SLOW_MS,
      annotate: (annotation) => info.annotations.push(annotation),
    })
    expect(timings.networkMs).toBeGreaterThanOrEqual(OFFER_DELAY_MS)
  })
}
