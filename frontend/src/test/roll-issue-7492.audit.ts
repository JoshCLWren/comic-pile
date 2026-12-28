import type { Page, Request as PlaywrightRequest } from '@playwright/test'
import { expect, test } from './fixtures'
import { gateRollOffers } from './gatedRollOffers'
import { openRollPage } from './rollStageFixtures'

const POOL = '/api/v2/roll/eligible-issue-ids'
const offers = [
  { threadId: 1, issueId: 10, title: 'Daredevil', issueNumber: '174', result: 1 },
  { threadId: 2, issueId: 20, title: 'Void Rivals', issueNumber: '3', result: 2 },
]

declare global {
  interface Window {
    __poolReadSamples7492: Array<{ action: number; title: string }>
  }
}

/** Keep the probe independent of the mocked browser performance clock. */
async function instrumentPoolReads(page: Page): Promise<void> {
  await page.addInitScript((path) => {
    const samples: Window['__poolReadSamples7492'] = []
    window.__poolReadSamples7492 = samples
    let action = 0
    document.addEventListener('click', ({ target }) => {
      if (!(target instanceof Element) ||
        !target.closest('[data-testid="main-die-3d"], [data-testid="reroll-offer"]')) return
      action += 1
    }, { capture: true })

    const sample = (url: string, method: string) => {
      if (method.toUpperCase() !== 'GET' || new URL(url, location.href).pathname !== path) return
      const headings = document.querySelectorAll<HTMLElement>(
        '[data-testid="roll-rate-stage"] [data-testid="comic-header-title"]',
      )
      const visible = Array.from(headings).find((heading) => heading.getClientRects().length > 0 &&
        !heading.closest('[hidden], [inert]') && getComputedStyle(heading).visibility === 'visible')
      samples.push({ action, title: visible?.textContent ?? '' })
    }
    const fetch = window.fetch.bind(window)
    window.fetch = (input, init) => {
      const request = input instanceof Request ? input : null
      sample(request?.url ?? String(input), init?.method ?? request?.method ?? 'GET')
      return fetch(input, init)
    }
    const open = XMLHttpRequest.prototype.open
    XMLHttpRequest.prototype.open = function (
      this: XMLHttpRequest,
      ...args: [method: string, url: string | URL, async?: boolean, username?: string | null, password?: string | null]
    ) {
      const [method, url] = args
      this.addEventListener('loadstart', () => sample(String(url), method), { once: true })
      return open.call(this, method, url, args[2] ?? true, args[3], args[4])
    }
  }, POOL)
}

/** Wait for the reveal's animation-frame refresh and any work it schedules at completion. */
async function settlePoolReads(page: Page, pending: Set<PlaywrightRequest>): Promise<void> {
  for (let round = 0; round < 2; round += 1) {
    await page.evaluate(() => new Promise<void>((resolve) => {
      requestAnimationFrame(() => requestAnimationFrame(() => resolve()))
    }))
    await expect.poll(() => pending.size, { message: 'eligibility responses completed' }).toBe(0)
  }
}

function trackPoolReads(page: Page): Set<PlaywrightRequest> {
  const pending = new Set<PlaywrightRequest>()
  page.on('request', (request) => {
    if (request.method() === 'GET' && new URL(request.url()).pathname === POOL) pending.add(request)
  })
  page.on('requestfinished', (request) => pending.delete(request))
  page.on('requestfailed', (request) => pending.delete(request))
  return pending
}

async function poolReadsByAction(page: Page, action: number): Promise<string[]> {
  return page.evaluate((current) =>
    window.__poolReadSamples7492.filter(sample => sample.action === current).map(sample => sample.title),
  action)
}

function expectPoolReadBudget(observed: string[], title: string): void {
  expect(observed.length, `eligibility request count for ${title}`).toBeLessThanOrEqual(1)
  for (const atStart of observed) expect(atStart).toContain(title)
}

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`#7492 the roll and reroll reveal before any pool read at ${viewport.width}px`, async ({ page }) => {
    await page.clock.install()
    await instrumentPoolReads(page)
    const pending = trackPoolReads(page)
    await openRollPage(page, viewport, { value: 6 }, { offers })
    // Register after the fixture so its wildcard route cannot answer the POST first.
    const offerGates = await gateRollOffers(page, offers.length)
    const die = page.getByTestId('main-die-3d')
    await expect(die).toBeEnabled()
    // A real initial read proves the probe, without forcing a read after either offer.
    await expect.poll(() => poolReadsByAction(page, 0)).not.toHaveLength(0)
    await settlePoolReads(page, pending)

    let poolGate: Promise<void> = Promise.resolve()
    await page.route('**/api/v2/roll/eligible-issue-ids*', async (route) => {
      await poolGate
      await route.fallback()
    })
    const result = page.getByTestId('roll-rate-stage')
    for (const [index, offer] of offers.entries()) {
      let release!: () => void
      poolGate = new Promise<void>((resolve) => { release = resolve })
      try {
        await (index === 0 ? die : result.getByTestId('reroll-offer')).click()
        await offerGates[index].requested
        await page.clock.runFor(2000)
        await expect(result).toBeHidden()
        expect(await poolReadsByAction(page, index + 1)).toEqual([])
        offerGates[index].release()
        // Resume so post-response timers/RAF fire when the real fallback response arrives.
        await page.clock.resume()
        const heading = result.getByTestId('comic-header-title').first()
        await expect(heading).toBeVisible({ timeout: 15000 })
        await expect(heading).toContainText(offer.title, { timeout: 15000 })
        // Still holding every eligibility response: the new result is usable without any of them.
        await expect(page.getByTestId('read-offer')).toBeEnabled()
      } finally {
        offerGates[index].release()
        release()
      }
      await settlePoolReads(page, pending)
    }
    // Check both actions at the end: a late first-roll read is never erased before the reroll.
    for (const [index, offer] of offers.entries()) {
      expectPoolReadBudget(await poolReadsByAction(page, index + 1), offer.title)
    }
  })
}

test('#7492 observer rejects a delayed duplicate after the first response', async ({ page }) => {
  await instrumentPoolReads(page)
  const pending = trackPoolReads(page)
  await page.route('**/audit-7492-observer-control', (route) => route.fulfill({
    contentType: 'text/html',
    body: '<button data-testid="main-die-3d">Roll</button>' +
      '<section data-testid="roll-rate-stage"><h1 data-testid="comic-header-title">Control</h1></section>',
  }))
  await page.route('**/api/v2/roll/eligible-issue-ids', (route) => route.fulfill({ json: {} }))
  await page.goto('/audit-7492-observer-control')
  await page.getByTestId('main-die-3d').click()
  await page.evaluate(async (path) => { await (await fetch(path)).json() }, POOL)
  const beforeDuplicate = await poolReadsByAction(page, 1)
  expect(beforeDuplicate).toEqual(['Control'])
  expectPoolReadBudget(beforeDuplicate, 'Control')

  // Dispatch a second read after a completed response and a new frame, not as part of the initial burst.
  await page.evaluate(async (path) => {
    await new Promise<void>((resolve) => requestAnimationFrame(() => resolve()))
    await (await fetch(path)).json()
  }, POOL)
  await settlePoolReads(page, pending)
  const afterDuplicate = await poolReadsByAction(page, 1)
  expect(afterDuplicate).toEqual(['Control', 'Control'])
  expect(() => expectPoolReadBudget(afterDuplicate, 'Control')).toThrow('eligibility request count')
})
