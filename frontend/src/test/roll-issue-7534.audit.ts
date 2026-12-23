import { setTimeout as delay } from 'node:timers/promises'
import { expect } from '@playwright/test'
import { test } from './fixtures'
import { FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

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
  test(`cover wall recedes behind the tappable die at ${viewport.width}px`, async ({ page }) => {
    await page.route('https://covers.example.test/art/**', async (route) => {
      const panel = Number(new URL(route.request().url()).pathname.split('/').pop()?.split('.')[0])
      await route.fulfill({
        contentType: 'image/svg+xml',
        body: `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 96"><rect width="64" height="96" fill="hsl(${panel * 55} 60% 45%)"/><path d="M0 82L64 6M0 90L64 14" stroke="white" stroke-width="3"/><text x="5" y="28" fill="white">${panel + 1}</text></svg>`,
      })
    })
    await page.route('**/api/v2/roll/offer*', async (route) => {
      if (route.request().method() === 'POST') await delay(2000)
      await route.fallback()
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
    // Roll now also carries the shell's shared ambient wall (#7799); this
    // audit measures the creator exhibit inside the stage.
    const canvas = page.getByTestId('creator-showcase-wall').getByTestId('ambient-cover-canvas')
    await expect(canvas).toHaveAttribute('data-art-ready', 'true')
    const scrim = canvas.getByTestId('ambient-cover-scrim')
    await expect(scrim).toHaveCSS('backdrop-filter', /blur\([1-9]/)
    await expect(scrim).toHaveCSS('mask-image', /radial-gradient/)
    await expect(scrim).toHaveCSS('pointer-events', 'none')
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
    await die.click()
    // Wait for the page to record both the tap and its acknowledgement
    // (interaction), which happens before the delayed offer response arrives.
    await page.waitForFunction(() => window.__rollT0 !== undefined && window.__rollT1 !== undefined)
    // Network completion: the offer response carries the injected (~2s)
    // latency, so it is expected to be slow; do not bound the UI by it.
    await page.waitForResponse((response) =>
      new URL(response.url()).pathname === '/api/v2/roll/offer' &&
      response.request().method() === 'POST' && response.ok(),
    )
    await page.evaluate(() => { window.__rollT2 = performance.now() })
    // Verify the eventual winner.
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1', { timeout: 15000 })
    const timings = await page.evaluate(() => ({
      interactionMs: window.__rollT1! - window.__rollT0!,
      networkMs: window.__rollT2! - window.__rollT1!,
    }))
    // The tap is acknowledged within the interaction budget (measured inside
    // the page), while the offer retains the realistic injected latency (~2s),
    // which is asserted separately from the UI interaction.
    expect(timings.interactionMs).toBeLessThanOrEqual(1000)
    expect(timings.networkMs).toBeGreaterThanOrEqual(1500)
  })
}
