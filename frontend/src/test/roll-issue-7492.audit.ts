import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const POOL = '/api/v2/roll/eligible-issue-ids'
const DELAY_MS = 2000
const offers = [
  { threadId: 1, issueId: 10, title: 'Daredevil', issueNumber: '174', result: 1 },
  { threadId: 2, issueId: 20, title: 'Void Rivals', issueNumber: '3', result: 2 },
]

/** Sample the actual visible result at request start, not later at route interception/response. */
async function instrumentPoolReads(page: Page): Promise<void> {
  await page.addInitScript((path) => {
    const sample = (url: string) => {
      if (new URL(url, location.href).pathname !== path) return
      const headings = document.querySelectorAll<HTMLElement>(
        '[data-testid="roll-rate-stage"] [data-testid="comic-header-title"]',
      )
      const visible = Array.from(headings).find((heading) => heading.getClientRects().length > 0 &&
        !heading.closest('[hidden], [inert]') && getComputedStyle(heading).visibility === 'visible')
      performance.mark('pool-read', { detail: visible?.textContent ?? null })
    }
    const fetch = window.fetch.bind(window)
    window.fetch = (input, init) => {
      sample(input instanceof Request ? input.url : String(input))
      return fetch(input, init)
    }
    const open = XMLHttpRequest.prototype.open
    XMLHttpRequest.prototype.open = function (
      this: XMLHttpRequest,
      ...args: [method: string, url: string | URL, async?: boolean, username?: string | null, password?: string | null]
    ) {
      const [method, url] = args
      this.addEventListener('loadstart', () => sample(String(url)), { once: true })
      return open.call(this, method, url, args[2] ?? true, args[3], args[4])
    }
  }, POOL)
}

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`#7492 the roll and reroll reveal before any pool read at ${viewport.width}px`, async ({ page }) => {
    await instrumentPoolReads(page)
    let offerCount = 0
    await page.route('**/api/v2/roll/offer', async (route) => {
      if (route.request().method() === 'POST') {
        offerCount += 1
        await new Promise<void>((resolve) => setTimeout(resolve, DELAY_MS))
      }
      await route.fallback()
    })
    await openRollPage(page, viewport, { value: 6 }, { offers })
    const die = page.getByTestId('main-die-3d')
    await expect(die).toBeEnabled()
    // Positive control: the real initial read traveled through the instrumentation.
    expect(await page.evaluate(() => performance.getEntriesByName('pool-read').length)).toBeGreaterThan(0)

    let poolGate: Promise<void> = Promise.resolve()
    await page.route('**/api/v2/roll/eligible-issue-ids*', async (route) => {
      await poolGate
      await route.fallback()
    })
    const result = page.getByTestId('roll-rate-stage')
    for (const [index, offer] of offers.entries()) {
      let release!: () => void
      poolGate = new Promise<void>((resolve) => { release = resolve })
      await page.evaluate(() => performance.clearMarks('pool-read'))
      try {
        await (index === 0 ? die : result.getByTestId('reroll-offer')).click()
        const heading = result.getByTestId('comic-header-title').first()
        await expect(heading).toBeVisible({ timeout: 15000 })
        await expect(heading).toContainText(offer.title, { timeout: 15000 })
        // Still holding EVERY eligibility response: the matching result is usable without any of them.
        await expect(result.locator('#rating-input')).toBeEnabled()
        expect(offerCount).toBe(index + 1)
      } finally {
        release()
      }
      // Include work scheduled by the reveal or by completion of the optional pool refresh.
      await page.waitForLoadState('networkidle')
      const observed = await page.evaluate(() =>
        performance.getEntriesByName('pool-read').map((entry) => entry instanceof PerformanceMark ? String(entry.detail ?? '') : ''),
      )
      expect(observed.length).toBeLessThanOrEqual(1)
      for (const atStart of observed) expect(atStart).toContain(offer.title)
    }
  })
}
