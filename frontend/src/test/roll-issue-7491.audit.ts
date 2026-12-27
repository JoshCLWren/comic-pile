import { gateRollOffers } from './gatedRollOffers'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

declare global {
  interface Window {
    roll7491: { wanted: string; tap: number; offerStarts: number[]; forbidden: string[]; observed: string[] }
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
      const audit: Window['roll7491'] = { wanted: '', tap: 0, offerStarts: [], forbidden: [], observed: [] }
      window.roll7491 = audit
      const record = (url: string) => {
        if (!audit.tap) return
        const target = new URL(url, location.href)
        const path = target.pathname
        if (path === '/api/v2/roll/offer') audit.offerStarts.push(performance.now())
        if (!/^\/api\/v2\/(?:creators\/summaries|issues\/\d+\/affinity)\/?$/.test(path)) return
        const panel = document.querySelector<HTMLElement>('[data-testid="roll-rate-stage"]')
        const title = panel?.querySelector('[data-testid="comic-header-title"]')
        if (!panel?.getClientRects().length || panel.inert || !title?.textContent?.includes(audit.wanted)) {
          audit.forbidden.push(path)
        } else {
          audit.observed.push(path.endsWith('/summaries') ? target.searchParams.get('keys') ?? '' : path)
        }
      }
      const originalFetch = window.fetch
      window.fetch = function (input, init) {
        record(input instanceof Request ? input.url : String(input))
        return originalFetch.call(this, input, init)
      }
      const originalOpen = XMLHttpRequest.prototype.open
      XMLHttpRequest.prototype.open = function (
        method: string, url: string | URL, async: boolean = true, username?: string | null, password?: string | null,
      ) {
        this.addEventListener('loadstart', () => record(String(url)), { once: true })
        originalOpen.call(this, method, url, async, username, password)
      }
    })
    const gates = await gateRollOffers(page, 2)
    const offers = [
      { threadId: 1, issueId: 10, title: 'Daredevil', issueNumber: '174', result: 1, dieSize: 6 },
      { threadId: 2, issueId: 20, title: 'Void Rivals', issueNumber: '3', result: 2, dieSize: 8 },
    ]
    // Page routes override the context defaults (which intentionally return no metadata).
    // Each exact issue has a different creator key, so the second call cannot hit the first cache entry.
    for (const offer of offers) {
      await page.route(`**/api/v2/issues/${offer.issueId}/comicvine*`, route => route.fulfill({ json: {
        comicvine_issue_id: String(offer.issueId), comicvine_url: null, series_name: offer.title,
        series_id: offer.threadId, issue_number: offer.issueNumber, name: offer.title,
        description: null, image_url: null, cover_date: null, store_date: null, story_arcs: [],
        creators: [{ creator_id: offer.issueId, name: `Writer ${offer.issueId}`, roles: ['writer'] }],
      } }))
      await page.route(`**/api/v2/issues/${offer.issueId}/affinity`, route => route.fulfill({ json: {
        issue_id: offer.issueId, status: 'insufficient_history', estimate: null, contributions: [],
      } }))
    }
    await page.route('**/api/v2/creators/summaries*', route => route.fulfill({ json: { summaries: {}, coverage: null } }))
    await openRollPage(page, viewport, { value: 6 }, { offers, identityByIssue: {
      10: { threadId: 1, title: 'Daredevil', comicVineIssueId: '10' },
      20: { threadId: 2, title: 'Void Rivals', comicVineIssueId: '20' },
    } })
    const result = page.getByTestId('roll-rate-stage')
    for (const [index, offer] of offers.entries()) {
      const action = index === 0 ? page.getByTestId('main-die-3d') : result.getByTestId('reroll-offer')
      await action.evaluate((button, wanted) => {
        button.addEventListener('click', () => {
          Object.assign(window.roll7491, { wanted, tap: performance.now(), offerStarts: [], forbidden: [], observed: [] })
        }, { capture: true, once: true })
      }, offer.title)
      await action.click()
      await gates[index].requested
      await expect(page.getByTestId('main-die-3d')).toHaveAttribute('aria-busy', 'true')
      expect(await page.evaluate(() => window.roll7491.forbidden)).toEqual([])
      gates[index].release()
      await expect(result.getByTestId('comic-header-title')).toContainText(offer.title, { timeout: 15_000 })
      await expect(result).toBeVisible()
      const trace = await page.evaluate(() => window.roll7491)
      expect(trace.tap).toBeGreaterThan(0)
      expect(trace.offerStarts).toHaveLength(1)
      // Require both network reads on each reveal. A missing fixture or broken observer must fail.
      await expect.poll(() => page.evaluate(() => window.roll7491.observed)).toEqual(expect.arrayContaining([
        `creator:${offer.issueId}`, `/api/v2/issues/${offer.issueId}/affinity`,
      ]))
      expect(await page.evaluate(() => window.roll7491.forbidden)).toEqual([])
    }
  })
}
