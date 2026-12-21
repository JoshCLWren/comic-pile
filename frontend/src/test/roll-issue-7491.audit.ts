import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

declare global {
  interface Window {
    roll7491: { wanted: string; tap: number; offerStarts: number[]; forbidden: string[] }
  }
}

for (const viewport of [
  { name: 'phone', width: 390, height: 844 },
  { name: 'desktop', width: 1440, height: 900 },
]) {
  test(`#7491 roll and reroll start no creator/affinity reads before reveal at ${viewport.width}px`, async ({ page }) => {
    // Observe at dispatch, not response completion: an aborted or still-pending
    // read is a violation too. Both transports and the tap use the page clock.
    await page.addInitScript(() => {
      const audit = window.roll7491 = {
        wanted: '', tap: 0, offerStarts: [] as number[], forbidden: [] as string[],
      }
      const record = (url: string) => {
        if (!audit.tap) return
        const path = new URL(url, location.href).pathname
        if (path === '/api/v2/roll/offer') audit.offerStarts.push(performance.now())
        if (!/^\/api\/v2\/(?:creators\/summaries|issues\/\d+\/affinity)\/?$/.test(path)) return
        const panel = document.querySelector<HTMLElement>('[data-testid="roll-rate-stage"]')
        const title = panel?.querySelector('[data-testid="comic-header-title"]')
        if (!panel?.getClientRects().length || panel.inert || !title?.textContent?.includes(audit.wanted)) {
          audit.forbidden.push(path)
        }
      }
      const originalFetch = window.fetch
      window.fetch = function (input, init) {
        record(input instanceof Request ? input.url : String(input))
        return originalFetch.call(this, input, init)
      }
      const originalOpen = XMLHttpRequest.prototype.open
      XMLHttpRequest.prototype.open = function (
        method: string, url: string | URL, async = true, username?: string | null, password?: string | null,
      ) {
        this.addEventListener('loadstart', () => record(String(url)), { once: true })
        originalOpen.call(this, method, url, async, username, password)
      }
    })
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') await new Promise(resolve => setTimeout(resolve, 2000))
      await route.fallback()
    })
    const offers = [
      { threadId: 1, issueId: 10, title: 'Daredevil', issueNumber: '174', result: 1, dieSize: 6 },
      { threadId: 2, issueId: 20, title: 'Void Rivals', issueNumber: '3', result: 2, dieSize: 8 },
    ]
    await openRollPage(page, viewport, { value: 6 }, { offers })
    const result = page.getByTestId('roll-rate-stage')
    for (const [index, offer] of offers.entries()) {
      const action = index === 0 ? page.getByTestId('main-die-3d') : result.getByTestId('reroll-offer')
      await action.evaluate((button, wanted) => {
        button.addEventListener('click', () => {
          Object.assign(window.roll7491, { wanted, tap: performance.now(), offerStarts: [], forbidden: [] })
        }, { capture: true, once: true })
      }, offer.title)
      await action.click()
      await expect(result.getByTestId('comic-header-title')).toContainText(offer.title, { timeout: 15_000 })
      await expect(result).toBeVisible()
      const trace = await page.evaluate(() => ({ ...window.roll7491, now: performance.now() }))
      expect(trace.tap).toBeGreaterThan(0)
      expect(trace.offerStarts).toHaveLength(1)
      expect(trace.now - trace.offerStarts[0]).toBeGreaterThanOrEqual(1950)
      expect(trace.forbidden).toEqual([])
    }
  })
}
