/**
 * Issue #4503 (parent #4499): reading/continuity request budgets.
 *
 * These are authenticated browser/network checks against the real app shell:
 * exact HTTP method + path counts for each route's cold load. The deterministic
 * per-action matrix lives in `src/unit/continuityRequestBudget.test.tsx`; this
 * spec proves the same budgets hold in Chromium with the production build and
 * real auth. The retired identity-inbox badge is no longer part of the shell.
 */
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'

type ApiCall = { method: string; path: string; query: URLSearchParams }

function collectApiCalls(page: Page): ApiCall[] {
  const calls: ApiCall[] = []
  page.on('request', (request) => {
    const url = new URL(request.url())
    if (!url.pathname.startsWith('/api/')) return
    calls.push({ method: request.method(), path: url.pathname, query: url.searchParams })
  })
  return calls
}

function countCalls(calls: ApiCall[], method: string, path: string): number {
  return calls.filter((call) => call.method === method && call.path === path).length
}

/**
 * Wait until the expected traffic has arrived, then allow one short quiet
 * window so a duplicate request fired from a late effect still fails the
 * exact budget below instead of racing the assertion.
 */
async function settleCalls(page: Page, count: () => number, minimum = 1) {
  await expect.poll(count, { timeout: 15000 }).toBeGreaterThanOrEqual(minimum)
  await page.waitForTimeout(300)
}

test.describe('Issue #4503 route request budgets', () => {
  test('crossover events route requests groups once and no threads until expanded', async ({ authenticatedPage }) => {
    const page = authenticatedPage
    const calls = collectApiCalls(page)

    // The retired /continuity-plans/events page also loaded every thread; the
    // canonical Crossovers page defers thread reads until a group expands (#3678).
    await page.goto('/crossovers/events')
    await expect(page.getByRole('heading', { name: 'Crossover events' })).toBeVisible()
    await settleCalls(page, () => countCalls(calls, 'GET', '/api/v2/readingOrderGroups'), 1)

    expect(countCalls(calls, 'GET', '/api/v2/readingOrderGroups')).toBe(1)
    expect(countCalls(calls, 'GET', '/api/v2/threads')).toBe(0)
  })
})
